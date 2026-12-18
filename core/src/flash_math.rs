//! Bit-exact ports of the `Math` functions of Flash Player 32 on macOS x86_64, which are the
//! system libm's.
//!
//! `sin`, `cos`, `tan` (`sincostan.c`), `atan` (`atan.c`), `asin` (`asin.c`) and `acos`
//! (`acos.c`, both without `long double`) are ported from Apple Libm (Libm-2026), licensed under
//! the Apple Public Source License 2.0. `atan2`, `exp` and `log` are ported from the x86_64
//! `libsystem_m.dylib`.

#![allow(clippy::excessive_precision)]

const TINY: f64 = f64::from_bits(0x0010000000000000);
const HALF_PI: f64 = f64::from_bits(0x3ff921fb54442d18);
const PI: f64 = f64::from_bits(0x400921fb54442d18);
/// The default NaN of x86 SSE2, which is what invalid operations like `inf - inf` produce there.
const INVALID: f64 = f64::from_bits(0xfff8000000000000);
const SPLITTER: f64 = f64::from_bits(0x41a0000002000000); // 0x1p27 + 1

const fn from_bits<const N: usize>(bits: [u64; N]) -> [f64; N] {
    let mut r = [0.0; N];
    let mut i = 0;
    while i < N {
        r[i] = f64::from_bits(bits[i]);
        i += 1;
    }
    r
}

/// `c[0] + y * (c[1] + y * (c[2] + ...))`, evaluated from the highest coefficient down.
#[inline(always)]
fn horner(y: f64, c: &[f64]) -> f64 {
    let mut i = c.len() - 1;
    let mut r = c[i];
    while i > 0 {
        i -= 1;
        r = r * y + c[i];
    }
    r
}

// sincostan.c

const BOUND_DENORMAL: u64 = 0x0010000000000000;
const BOUND_TRIVIAL_SIN: u64 = 0x3e57137449123ef7;
const BOUND_TRIVIAL_COS: u64 = 0x3e46a09e667f3bcd;
const BOUND_TRIVIAL_TAN: u64 = 0x3e5250bfe1b082f5;
const BOUND_POLYNOMIAL: u64 = 0x3fe921fb54442d18;
const BOUND_MEDIUM: u64 = 0x412000013be57a40;
const BOUND_FULL: u64 = 0x7ff0000000000000;

fn reduce_full(x: f64) -> (f64, u32) {
    const INTEGER_BIAS: f64 = f64::from_bits(0x4338000000000000);

    let ec = ((x.to_bits() >> 52) & 0x7ff) as i32 - (1023 + 33);
    let k = ((ec + 26) * (607 * 4)) >> 16;
    let m = 27 * k - ec;
    let offset = (m >> 3) as usize;

    let x = x * f64::from_bits(0x26f0000000000000); // 0x1p-400
    let x_dekker = x * SPLITTER;
    let x0 = x_dekker - (x_dekker - x);
    let x1 = x - x0;

    let p = &TWO_OVER_PI_WITH_OFFSET[offset][k as usize..];
    let fp = |i: usize| f64::from_bits(p[i]);

    let f0 = x1 * fp(0) + fp(1) * x0;
    let mut f = x1 * fp(1) + fp(2) * x0;
    let fi = f0 + f;
    let fi_biased = fi + INTEGER_BIAS;
    let a = (fi_biased.to_bits() & 3) as u32;
    let fint = fi_biased - INTEGER_BIAS;

    f += f0 - fint;
    f += x1 * fp(2) + fp(3) * x0;
    f += x1 * fp(3) + fp(4) * x0;
    f += x1 * fp(4) + fp(5) * x0;
    f += x1 * fp(5) + fp(6) * x0;

    (f * HALF_PI, a)
}

fn reduce_medium(x: f64) -> (f64, u32) {
    const INVERSE_PERIOD: f64 = f64::from_bits(0x3fe45f306dc9c883);
    const PERIOD0: f64 = f64::from_bits(0x3ff921fb54440000);
    const PERIOD1: f64 = f64::from_bits(0x3d868c234c4c0000);
    const PERIOD2: f64 = f64::from_bits(0x3b298a2e03707345);
    const SHIFT: f64 = f64::from_bits(0x4338000000000000);

    let n = x * INVERSE_PERIOD + SHIFT - SHIFT;
    let a = (n as i32 & 3) as u32;
    let np0 = n * PERIOD0;
    let np1 = n * PERIOD1;
    let np2 = n * PERIOD2;
    let x00 = x - np0;
    let x10 = x00 - np1;
    let x11 = x00 - x10 - np1;
    let t = x11 - np2;
    (x10 + t, a)
}

fn sinp(r: f64) -> f64 {
    const P: [f64; 6] = [
        -1.66666666666666307295E-1,
        8.33333333332211858878E-3,
        -1.98412698295895385996E-4,
        2.75573136213857245213E-6,
        -2.50507477628578072866E-8,
        1.58962301576546568060E-10,
    ];
    let rr = r * r;
    r + r * rr * horner(rr, &P)
}

fn cosp(r: f64) -> f64 {
    const P: [f64; 8] = [
        1.0,
        -0.5,
        4.16666666666665929218E-2,
        -1.38888888888730564116E-3,
        2.48015872888517045348E-5,
        -2.75573141792967388112E-7,
        2.08757008419747316778E-9,
        -1.13585365213876817300E-11,
    ];
    horner(r * r, &P)
}

/// Reduces `x` modulo pi/2 into a residue and quadrant, or returns NaN for non-finite `x`.
#[inline(always)]
fn reduce(x: f64, xk: u64) -> Result<(f64, u32), f64> {
    if xk < BOUND_POLYNOMIAL {
        Ok((x, 0))
    } else if xk < BOUND_MEDIUM {
        Ok(reduce_medium(x))
    } else if xk < BOUND_FULL {
        Ok(reduce_full(x))
    } else if x.is_nan() {
        // Quiets a signaling NaN, like the original's `x - x`.
        Err(x + x)
    } else {
        Err(INVALID)
    }
}

pub fn sin(x: f64) -> f64 {
    let xk = x.to_bits() & 0x7fffffffffffffff;
    if xk < BOUND_DENORMAL {
        return x * f64::from_bits(0x3fefffffffffffff);
    }
    if xk < BOUND_TRIVIAL_SIN {
        return x;
    }
    match reduce(x, xk) {
        Ok((r, 0)) => sinp(r),
        Ok((r, 1)) => cosp(r),
        Ok((r, 2)) => -sinp(r),
        Ok((r, _)) => -cosp(r),
        Err(nan) => nan,
    }
}

pub fn cos(x: f64) -> f64 {
    let xk = x.to_bits() & 0x7fffffffffffffff;
    if x == 0.0 || xk < BOUND_TRIVIAL_COS {
        return 1.0;
    }
    match reduce(x, xk) {
        Ok((r, 0)) => cosp(r),
        Ok((r, 1)) => -sinp(r),
        Ok((r, 2)) => -cosp(r),
        Ok((r, _)) => sinp(r),
        Err(nan) => nan,
    }
}

pub fn tan(x: f64) -> f64 {
    let xk = x.to_bits() & 0x7fffffffffffffff;
    if xk < BOUND_DENORMAL {
        return x * f64::from_bits(0x3fefffffffffffff);
    }
    if xk < BOUND_TRIVIAL_TAN {
        return x;
    }
    match reduce(x, xk) {
        Ok((r, 0 | 2)) => sinp(r) / cosp(r),
        Ok((r, _)) => -cosp(r) / sinp(r),
        Err(nan) => nan,
    }
}

// atan.c

fn atan_tail(x: f64) -> f64 {
    const P: [f64; 11] = from_bits([
        0xbfd5555555554a51,
        0x3fc999999989ebca,
        0xbfc249248e1422e3,
        0x3fbc71c5edfed480,
        0xbfb745b7f2d72663,
        0x3fb3afd7a0e6eb75,
        0xbfb104146b1a1ae8,
        0x3fad78252fa69c1c,
        0xbfa81d33e401836d,
        0x3fa007733e06ceb3,
        0xbf883dafda7bd3fd,
    ]);
    const P000: f64 = f64::from_bits(0x3ff921fb54442d18);
    const P001: f64 = f64::from_bits(0x3c91a62633145c07);

    if f64::from_bits(0x4340000000000000) <= x {
        return HALF_PI + TINY;
    }
    if x.is_nan() {
        return x + x;
    }
    let y = 1.0 / x;
    let y2 = y * y;
    P001 - (horner(y2, &P) * y2 * y + y) + P000
}

fn atani0(x: f64) -> f64 {
    const P: [f64; 12] = from_bits([
        0xbfd555555555551b,
        0x3fc99999999918d8,
        0xbfc2492492179ca3,
        0x3fbc71c7096c2725,
        0xbfb745cf51795b21,
        0x3fb3b113f18ac049,
        0xbfb10f31279ec05d,
        0x3fadfe7b9674ae37,
        0xbfaa38cf590469ec,
        0x3fa56cdb5d887934,
        0xbf9c0eb85f543412,
        0x3f84a9f5c4724056,
    ]);
    let x2 = x * x;
    horner(x2, &P) * x2 * x + x
}

fn atani1(x: f64) -> f64 {
    const P: [f64; 13] = from_bits([
        0x3fe1e00babdefed0,
        0x3fe702e05c0b8155,
        0xbfd4af2b78215a1b,
        0x3f95d0b7e9e69054,
        0x3fba1247ca5d9475,
        0xbfb519e110f61b54,
        0x3f8a759263f377f2,
        0x3fa094966be2b531,
        0xbfa09bc0ab7f914c,
        0x3f7ff3b7c531aa4a,
        0x3f8950e69dcdd967,
        0xbf8d88d31abc3ae5,
        0x3f710f3e20f6a2e2,
    ]);
    horner(x - f64::from_bits(0x3fe4000000000027), &P)
}

fn atani2(x: f64) -> f64 {
    const P: [f64; 12] = from_bits([
        0x3fe700a7c580ea7e,
        0x3fe21fb781196ac3,
        0xbfd1f6a8499714a2,
        0x3fb41b15e5e8dcd0,
        0x3f959bc93f81895a,
        0xbfa63b543effa4ef,
        0x3f9c90e92ac8d86c,
        0xbf791f7e2a7a338f,
        0xbf7ac1645739e676,
        0x3f8152311b180e6c,
        0xbf7265ef51b17db7,
        0x3f1ca7cde5de9bd7,
    ]);
    horner(x - f64::from_bits(0x3fec0000000f4213), &P)
}

fn atani3(x: f64) -> f64 {
    const P: [f64; 13] = from_bits([
        0x3feb96e5a78c5c40,
        0x3fdb1b1b1b1b1b3d,
        0xbfcac97826d58470,
        0x3fb3fd2b9f586a67,
        0xbf8bc317394714b7,
        0xbf82b01fc60cc37a,
        0x3f873a9328786665,
        0xbf7c0b993a09ce31,
        0x3f62fcdacdd6e5b5,
        0x3f2cbd49da316282,
        0xbf50120e602f6336,
        0x3f4a89224ff69018,
        0xbf3883d8959134b3,
    ]);
    horner(x - f64::from_bits(0x3ff2aaaaaaaaaa96), &P)
}

fn atani4(x: f64) -> f64 {
    const P: [f64; 12] = from_bits([
        0x3fef730bd281f69d,
        0x3fd3b13b13b13b0c,
        0xbfc22d719c06115e,
        0x3fac963c83985742,
        0xbf9135a0938ec462,
        0x3f613a254d6e5b7c,
        0x3f5dfaa5e77b7375,
        0xbf5f4ac1342182d2,
        0x3f525bad4d85cbe1,
        0xbf3e4eef429eb680,
        0x3f1b4e30d1ba3819,
        0x3f00280537f097f3,
    ]);
    horner(x - f64::from_bits(0x3ff8000000000003), &P)
}

fn atani5(x: f64) -> f64 {
    const P: [f64; 11] = from_bits([
        0x3ff124a85750fb5c,
        0x3fcd59ae78c11c49,
        0xbfb8ad3c44f10dc3,
        0x3fa2b090aad5f9dc,
        0xbf8881ec3d15241f,
        0x3f68cb82a74e0699,
        0xbf33182219e21362,
        0xbf32b9ad13db35a8,
        0x3f310f884eac0e0a,
        0xbf23045b70e93129,
        0x3f100b6a460ac05d,
    ]);
    horner(x - f64::from_bits(0x3ffd555555461337), &P)
}

pub fn atan(x: f64) -> f64 {
    const SMALL: f64 = f64::from_bits(0x3e4d12ed0af1a27f);
    const FIVE_THIRDS: f64 = 5.0 / 3.0;
    const FOUR_THIRDS: f64 = 4.0 / 3.0;

    if x < 0.0 {
        if x < -1.0 {
            if x < -FIVE_THIRDS {
                if x < -2.0 {
                    -atan_tail(-x)
                } else {
                    -atani5(-x)
                }
            } else if x < -FOUR_THIRDS {
                -atani4(-x)
            } else {
                -atani3(-x)
            }
        } else if x < -0.5 {
            if x < -0.75 { -atani2(-x) } else { -atani1(-x) }
        } else if x < -SMALL {
            atani0(x)
        } else if x <= -TINY {
            (TINY + 1.0) * x
        } else {
            x * TINY + x
        }
    } else if x <= 1.0 {
        if x <= 0.5 {
            if x > SMALL {
                atani0(x)
            } else if x >= TINY {
                (TINY + 1.0) * x
            } else if x == 0.0 {
                x
            } else {
                x * TINY + x
            }
        } else if x <= 0.75 {
            atani1(x)
        } else {
            atani2(x)
        }
    } else if x <= FIVE_THIRDS {
        if x <= FOUR_THIRDS {
            atani3(x)
        } else {
            atani4(x)
        }
    } else if x <= 2.0 {
        atani5(x)
    } else {
        atan_tail(x)
    }
}

// libsystem_m.dylib `atan2`. Pairs are (high, low) parts of the reduction offset, mirroring the
// packed SSE2 lanes of the original.

const PI_HL: [f64; 2] = from_bits([0x400921fb54440000, 0x3d968c234c4c6629]);
const HALF_PI_HL: [f64; 2] = from_bits([0x3ff921fb54440000, 0x3d868c234c4c6629]);
const QUARTER_PI_HL: [f64; 2] = from_bits([0x3fe921fb54440000, 0x3d768c234c4c6629]);
const ATAN_1_2_HL: [f64; 2] = from_bits([0x3fddac6705600000, 0x3d9bb4f68adfc88c]);
const ATAN_1_4_HL: [f64; 2] = from_bits([0x3fcf5b75f92c0000, 0x3d701bac55b71e7c]);
const ATAN_1_8_HL: [f64; 2] = from_bits([0x3fbfd5ba9aac0000, 0x3d47b6e32c89798a]);

#[inline(always)]
fn with_sign(v: f64, sign: f64) -> f64 {
    f64::from_bits(v.to_bits() | sign.to_bits())
}

#[inline(always)]
fn add_signed(acc: &mut [f64; 2], c: [f64; 2], sign: f64) {
    acc[0] += with_sign(c[0], sign);
    acc[1] += with_sign(c[1], sign);
}

#[inline(always)]
fn biased_exponent(v: f64) -> u32 {
    ((v.to_bits() >> 52) & 0x7ff) as u32
}

#[inline(always)]
fn trunc26(v: f64) -> f64 {
    f64::from_bits(v.to_bits() & 0xfffffffff8000000)
}

pub fn atan2(y: f64, x: f64) -> f64 {
    const P1: f64 = f64::from_bits(0xbfd555555555548f);
    const P1_LO: f64 = f64::from_bits(0xbc4027f9f7e28f03);
    const Q0: f64 = f64::from_bits(0x3fb2c93f48b79173);
    const QA: [f64; 2] = from_bits([0xc000bd56e27c9fd4, 0x3ffaf261ae1512b6]);
    const QB: [f64; 2] = from_bits([0x3feb594d97787601, 0x3ff9e459e5bf3b17]);
    const TWO_POW_256: f64 = f64::from_bits(0x4ff0000000000000);
    const TWO_POW_M256: f64 = f64::from_bits(0x2ff0000000000000);
    const TWO_POW_128: f64 = f64::from_bits(0x47f0000000000000);
    const TWO_POW_M128: f64 = f64::from_bits(0x37f0000000000000);
    const MINUS_TWO_POW_M64: f64 = f64::from_bits(0xbbf0000000000000);

    if y.is_nan() || x.is_nan() {
        return y + x;
    }

    // `sign` is the sign the next added angle gets; `off` accumulates the offset angle.
    let ay = y.abs();
    let mut sign = if y.is_sign_negative() { -0.0 } else { 0.0 };
    let mut off;
    let ax = x.abs();
    if x.is_sign_negative() {
        off = [
            with_sign(PI_HL[0], sign) + sign,
            with_sign(PI_HL[1], sign) + sign,
        ];
        sign = -sign;
    } else {
        off = [sign, sign];
    }

    if ax == ay {
        if ay != 0.0 {
            add_signed(&mut off, QUARTER_PI_HL, sign);
        }
        return off[0] + off[1];
    }

    let (small, large) = if ay > ax {
        add_signed(&mut off, HALF_PI_HL, sign);
        sign = -sign;
        (ax, ay)
    } else {
        (ay, ax)
    };

    // `b + err` is the denominator, `a` the numerator after rotating by atan(1/2^k).
    let mut a = small;
    let mut b = large;
    let mut err = 0.0;
    let e_large = biased_exponent(large);
    let rotate = if (0x200..0x5ff).contains(&e_large) {
        true
    } else if e_large <= 0x1ff {
        a *= TWO_POW_256;
        b *= TWO_POW_256;
        true
    } else if biased_exponent(small) < 0x5fb {
        false
    } else {
        a *= TWO_POW_M256;
        b *= TWO_POW_M256;
        true
    };
    if rotate {
        if a >= 0.5 * b {
            let na = a + -0.5 * b;
            let nb = b + 0.5 * a;
            err += a * 0.5 + (b - nb);
            add_signed(&mut off, ATAN_1_2_HL, sign);
            a = na;
            b = nb;
        }
        if a >= 0.25 * b {
            let na = a + -0.25 * b;
            let nb = b + 0.25 * a;
            err += 0.25 * a + (b - nb);
            add_signed(&mut off, ATAN_1_4_HL, sign);
            a = na;
            b = nb;
        }
        if a >= 0.125 * b {
            let na = a + -0.125 * b;
            let nb = b + 0.125 * a;
            err += a * 0.125 + (b - nb);
            add_signed(&mut off, ATAN_1_8_HL, sign);
            a = na;
            b = nb;
        }
    }

    let sa = with_sign(a, sign);
    let exponent_diff = biased_exponent(b).wrapping_sub(biased_exponent(sa));
    if exponent_diff <= 30 {
        let q = sa / b;
        let q2 = q * q;
        let bh = trunc26(b);
        let bl = b - bh;
        let p1q2 = P1 * q2;
        let u = p1q2 + 1.0;
        let qh = trunc26(q);
        let uh = trunc26(u);
        let ql = (sa - bh * qh - bl * qh - err * q) / b;
        let ul = 1.0 - uh + p1q2 + P1_LO;
        let head = qh * uh;
        let cross = ul * ql + (qh * ul + uh * ql);
        let qa = ((q2 + QA[0]) * q2 + QA[1]) * q2;
        let qb = ((q2 + QB[0]) * q2 + QB[1]) * q2;
        let tail = qb * (q * Q0) * qa;
        let s = off[0] + head;
        let s_err = off[0] - s + head;
        return off[1] + tail + cross + s_err + s;
    }

    if exponent_diff >= 61 && off[0] != 0.0 {
        return off[0] + off[1];
    }
    let q = sa / b * TWO_POW_128;
    if q == 0.0 {
        return off[0] + off[1];
    }
    (MINUS_TWO_POW_M64 * q + q) * TWO_POW_M128 + off[0] + off[1]
}

// asin.c and acos.c, double-double variants (`UseLongDouble` off), as in libsystem_m.dylib.

#[derive(Clone, Copy)]
struct Double2 {
    d0: f64,
    d1: f64,
}

#[inline(always)]
fn split(a: f64) -> (f64, f64) {
    let ap = a * SPLITTER;
    let a0 = a - ap + ap;
    (a0, a - a0)
}

#[inline(always)]
fn add112_right_smaller(a: f64, b: f64) -> Double2 {
    let d0 = a + b;
    Double2 {
        d0,
        d1: b - (d0 - a),
    }
}

#[inline(always)]
fn mul112(a: f64, b: f64) -> Double2 {
    let (a0, a1) = split(a);
    let (b0, b1) = split(b);
    let d0 = a * b;
    Double2 {
        d0,
        d1: a0 * b0 - d0 + a0 * b1 + a1 * b0 + a1 * b1,
    }
}

#[inline(always)]
fn add212_right_smaller(a: Double2, b: f64) -> Double2 {
    let c0 = a.d0 + b;
    let c1 = a.d0 - c0 + b + a.d1;
    let d0 = c0 + c1;
    Double2 {
        d0,
        d1: c0 - d0 + c1,
    }
}

#[inline(always)]
fn add221_right_smaller(a: Double2, b: Double2) -> f64 {
    let c0 = a.d0 + b.d0;
    let c1 = a.d0 - c0 + b.d0 + b.d1 + a.d1;
    c0 + c1
}

#[inline(always)]
fn sub211_right_smaller(a: Double2, b: f64) -> f64 {
    let c0 = a.d0 - b;
    let c1 = a.d0 - c0 - b + a.d1;
    c0 + c1
}

#[inline(always)]
fn sub221_right_smaller(a: Double2, b: Double2) -> f64 {
    let c0 = a.d0 - b.d0;
    let c1 = a.d0 - c0 - b.d0 - b.d1 + a.d1;
    c0 + c1
}

/// Approximately `a * b - 1`, for `a * b` near 1.
#[inline(always)]
fn mul121_special(a: f64, b: Double2) -> f64 {
    let (a0, a1) = split(a);
    let (b0, b1) = split(b.d0);
    a0 * b0 - 1.0 + a0 * b1 + a1 * b0 + a1 * b1 + a * b.d1
}

#[inline(always)]
fn mul22(a: Double2, b: Double2) -> (f64, f64) {
    let (a0, a1) = split(a.d0);
    let (b0, b1) = split(b.d0);
    let m0 = a.d0 * b.d0;
    let m1 = a0 * b0 - m0 + a0 * b1 + a1 * b0 + a1 * b1 + (a.d0 * b.d1 + a.d1 * b.d0);
    (m0, m1)
}

#[inline(always)]
fn mul222(a: Double2, b: Double2) -> Double2 {
    let (m0, m1) = mul22(a, b);
    let d0 = m0 + m1;
    Double2 {
        d0,
        d1: m0 - d0 + m1,
    }
}

#[inline(always)]
fn mul221(a: Double2, b: Double2) -> f64 {
    let (m0, m1) = mul22(a, b);
    m0 + m1
}

/// sqrt(1 - x) as a double-double, refined from `1 / sqrt(1 - x)` with Newton-Raphson.
#[inline(always)]
fn sqrt_one_minus(x: f64) -> Double2 {
    let e = 1.0 / (1.0 - x).sqrt();
    let ex = mul112(e, 1.0 - x);
    let e2x = mul121_special(e, ex);
    add212_right_smaller(ex, ex.d0 * -0.5 * e2x)
}

const HALF_PI_D2: Double2 = Double2 {
    d0: f64::from_bits(0x3ff921fb54442d18),
    d1: f64::from_bits(0x3c91a62633145c07),
};

fn asin_center(x: f64) -> f64 {
    const BOUND: f64 = f64::from_bits(0x3e57137449123ef5);
    const P: [f64; 12] = [
        0.1666666666666558995379880,
        0.0750000000029696112392353,
        0.0446428568582815922683933,
        0.0303819580081956423799529,
        0.0223717830666671020710108,
        0.0173593516996479249428647,
        0.0138885410156894774969889,
        0.0121483892822292648695383,
        0.0066153165197009078340075,
        0.0192942786775238654913582,
        -0.0158620440988475212803145,
        0.0316658385792867081040808,
    ];

    if (-BOUND..=BOUND).contains(&x) {
        return if -TINY < x && x < TINY {
            x - x * x
        } else {
            x * (TINY + 1.0)
        };
    }
    let x2 = x * x;
    horner(x2, &P) * x2 * x + x
}

fn asin_tail(x: f64) -> f64 {
    const P: [f64; 12] = [
        0.2145993335526539017488949,
        -0.0890259194305537131666744,
        0.0506659694457588602631748,
        -0.0331919619444009606270380,
        0.0229883479552557203133368,
        -0.0156746038587246716524035,
        0.0097868293573384001221447,
        -0.0052049731575223952626203,
        0.0021912255981979442677477,
        -0.0006702485124770180942917,
        0.0001307564187657962919394,
        -0.0000121189820098929624806,
    ];
    const P00: Double2 = Double2 {
        d0: f64::from_bits(0xbff921fb31e97d96),
        d1: f64::from_bits(0x3c9eab77149ad27c),
    };

    if 1.0 <= x {
        return if x == 1.0 { HALF_PI + TINY } else { INVALID };
    }
    let polynomial = horner(x, &P) * x;
    let t0 = sqrt_one_minus(x);
    add221_right_smaller(
        HALF_PI_D2,
        mul222(t0, add212_right_smaller(P00, polynomial)),
    )
}

pub fn asin(x: f64) -> f64 {
    if x < -0.5 {
        -asin_tail(-x)
    } else if x <= 0.5 {
        asin_center(x)
    } else {
        asin_tail(x)
    }
}

fn acos_center(x: f64) -> f64 {
    const BOUND: f64 = f64::from_bits(0x3ca8d313198a2e03);
    const P: [f64; 10] = [
        0.1666666666666251331848183,
        0.7500000000967090522908427e-1,
        0.4464285630020156622713320e-1,
        0.3038198238851575770651788e-1,
        0.2237115216935265224962544e-1,
        0.1736953298172084894468665e-1,
        0.1378527665685754961528021e-1,
        0.1277870997666947910124296e-1,
        0.4673473145155259234911049e-2,
        0.1951350766744288383625404e-1,
    ];

    if (-BOUND..=BOUND).contains(&x) {
        return HALF_PI + TINY;
    }
    let x2 = x * x;
    HALF_PI - (horner(x2, &P) * x2 * x + x)
}

fn acos_gap(x: f64) -> f64 {
    const P: [f64; 12] = [
        0.1666666544260252354339083,
        0.7500058936188719422797382e-1,
        0.4462999611462664666589096e-1,
        0.3054999576148835435598555e-1,
        0.2090953485621966528477317e-1,
        0.2626916834046217573905021e-1,
        -0.2496419961469848084029243e-1,
        0.1336320190979444903198404,
        -0.2609082745402891409913617,
        0.4154485118940996442799104,
        -0.3718481677216955169129325,
        0.1791132167840254903934055,
    ];

    let x2 = x * x;
    let poly = horner(x2, &P) * x2 * x;
    sub221_right_smaller(HALF_PI_D2, add112_right_smaller(x, poly))
}

fn acos_positive_tail(x: f64) -> f64 {
    const P: [f64; 11] = [
        -0.2145900291823555067724496,
        0.8895931658903454714161991e-1,
        -0.5037781062999805015401690e-1,
        0.3235271184788013959507217e-1,
        -0.2125492340970560944012545e-1,
        0.1307107321829037349021838e-1,
        -0.6921689208385164161272068e-2,
        0.2912114685670939037614086e-2,
        -0.8899459104279910976564839e-3,
        0.1730883544880830573920551e-3,
        -0.1594866672026418356538789e-4,
    ];
    const P00: Double2 = Double2 {
        d0: f64::from_bits(0x3ff921fa926d2f24),
        d1: f64::from_bits(0x3c4b4a23d0ecbb40),
    };

    if 1.0 <= x {
        return if x == 1.0 { 0.0 } else { INVALID };
    }
    let t0 = horner(x, &P) * x;
    let t1 = sqrt_one_minus(x);
    mul221(t1, add212_right_smaller(P00, t0))
}

fn acos_negative_tail(x: f64) -> f64 {
    const P: [f64; 12] = [
        1.5707956513160834076561054,
        0.2145907003920708442108238,
        0.8896369437915166409934895e-1,
        0.5039488847935731213671556e-1,
        0.3239698582040400391437898e-1,
        0.2133501549935443220662813e-1,
        0.1317423797769298396461497e-1,
        0.7016307696008088925432394e-2,
        0.2972670140131377611481662e-2,
        0.9157019394367251664320071e-3,
        0.1796407754831532447333023e-3,
        0.1670402962434266380655447e-4,
    ];
    const PI_D2: Double2 = Double2 {
        d0: f64::from_bits(0x400921fb54442d18),
        d1: f64::from_bits(0x3ca1a62633145c07),
    };

    if x <= -1.0 {
        return if x == -1.0 { PI + TINY } else { INVALID };
    }
    let poly = (1.0 + x).sqrt() * horner(x, &P);
    sub211_right_smaller(PI_D2, poly)
}

pub fn acos(x: f64) -> f64 {
    if x < -0.4 {
        if x < -0.6 {
            acos_negative_tail(x)
        } else {
            acos_gap(x)
        }
    } else if x <= 0.4 {
        acos_center(x)
    } else if x <= 0.6 {
        acos_gap(x)
    } else {
        acos_positive_tail(x)
    }
}

// libsystem_m.dylib `exp` and `log`.

pub fn exp(x: f64) -> f64 {
    const TO_INDEX: f64 = f64::from_bits(0x40a71547652b82fd); // 2048 / ln(2)
    const LN2_HI: f64 = f64::from_bits(0x3f362e42fefa0000); // ln(2) / 2048
    const LN2_LO: f64 = f64::from_bits(0x3cccf79abc9e3b3a);
    const HUGE: f64 = f64::from_bits(0x7fe0000000000000);
    const PA: [f64; 2] = from_bits([0xbfd7e362bbbc90b3, 0x4027bbe9629e67fa]);
    const PB: [f64; 2] = from_bits([0x401572a7e02b7bfa, 0x40242db3ad4914a8]);
    const P0: f64 = f64::from_bits(0x3f811af0c94fac8e);

    let hx = (x.to_bits() >> 32) as u32 & 0x7fffffff;
    let d = hx.wrapping_sub(0x3e100000);
    if d > 0x2800000 {
        return if (d as i32) < 0 {
            x + 1.0
        } else if x > 0.0 || x.is_nan() {
            x * HUGE * HUGE
        } else if x == f64::NEG_INFINITY {
            0.0
        } else {
            TINY * TINY
        };
    }

    let k = (x * TO_INDEX) as i32 & -16;
    if k >= 0x200000 {
        return x * HUGE * HUGE;
    }
    let n = k as f64;
    let r = x - LN2_HI * n - n * LN2_LO;
    let pa = (r + PA[0]) * r + PA[1];
    let pb = (r + PB[0]) * r + PB[1];
    let [t0, t1] = from_bits(EXP_TABLE[(k as usize & 0x7f0) >> 4]);
    let result = (r + t1) * P0 * pa * pb * t0 + t0;

    let e = (k as u32 & 0xfffff800).wrapping_add(0x1ff800) as i32;
    if e > 0 {
        result * f64::from_bits((e as u64) << 41)
    } else {
        result * f64::from_bits(((e + 0x1ff000) as u64) << 41) * TINY
    }
}

pub fn log(x: f64) -> f64 {
    const LN2_HI: f64 = f64::from_bits(0x3fe62e42f0000000);
    const LN2_LO: f64 = f64::from_bits(0x3e5df473de6af279);
    const PA: [f64; 2] = from_bits([0x3ff609d14c7ee9be, 0x3ff9de61616cdf2b]);
    const PB: [f64; 2] = from_bits([0xbff3f6ab6ec10818, 0x3ffab7d4f0547db7]);
    const QA: f64 = f64::from_bits(0xbff4bdc85df65fe6);
    const QB: f64 = f64::from_bits(0x3fc249449239443d);

    let mut hx = (x.to_bits() >> 32) as u32;
    let mut scaled = x;
    if hx.wrapping_sub(0x100000) >= 0x7fe00000 {
        if x.is_nan() {
            return x + x;
        }
        if x == 0.0 {
            return f64::NEG_INFINITY;
        }
        if x < 0.0 {
            return INVALID;
        }
        if hx >= 0x100000 {
            return x;
        }
        // Subnormal: scale by 2^1022 and correct the exponent below.
        scaled = f64::from_bits(x.to_bits() | 1f64.to_bits()) - 1.0;
        hx = ((scaled.to_bits() >> 32) as u32).wrapping_add(0xc0200000);
    }

    let index = ((((hx & 0xfffff) + 0x1000) & 0x1fe000) >> 13) as usize;
    let k = hx.wrapping_add(0xc0181000) as i32 >> 20;
    let [packed, l_lo] = LOG_TABLE[index];
    let c = f64::from_bits(packed << 32);
    let l_hi = f64::from_bits(packed & 0xffffffff00000000);
    let l_lo = f64::from_bits(l_lo);

    let m = f64::from_bits((scaled.to_bits() & 0x000fffffffffffff) | 1f64.to_bits());
    let r_hi = m * c - 1.0;
    let m_hi = f64::from_bits(m.to_bits() & 0xfffffffff8000000);
    let r_lo = (m - m_hi) * c + (m_hi * c - (r_hi + 1.0));
    let r = r_hi + r_lo;
    let pa = (PA[0] + r_hi) * r_hi + PA[1];
    let pb = (PB[0] + r_hi) * r_hi + PB[1];
    let poly = pa * ((QA + r_hi) * r) * (pb * (QB * r));

    if k == 0 {
        return r_lo + l_lo + poly + (r_hi + l_hi);
    }
    let k = k as f64;
    LN2_LO * k + l_lo + poly + r + (k * LN2_HI + l_hi)
}

// 27-bit windows of 2/pi * 0x1p400, in four rows shifted by 8 bits (see `reduce_full`).
const TWO_OVER_PI_WITH_OFFSET: [[u64; 45]; 4] = [
    [
        0x0000000000000000,
        0x58e45f3070000000,
        0xd731b1bbe8000000,
        0xd586b01ec8000000,
        0x53d5f47d50000000,
        0xd226447e48000000,
        0xd063ad4ce0000000,
        0x4ece21c820000000,
        0x4cffe51640000000,
        0xcb55085110000000,
        0x499586dca0000000,
        0xc80c8e2df0000000,
        0x465374b800000000,
        0x449924bbb0000000,
        0xc2ff62e6e0000000,
        0x413cfe1df0000000,
        0xbf938d3b58000000,
        0xbdd63045e0000000,
        0x3c01afa980000000,
        0xba744bb7b0000000,
        0xb8b6638fe0000000,
        0x371ad17e00000000,
        0xb57bec66e0000000,
        0xb3c4e33e58000000,
        0x3209cfa4e0000000,
        0x30608bf178000000,
        0xae8036be40000000,
        0x2d08ffc4c0000000,
        0xaac0fd3000000000,
        0xa99fc04340000000,
        0xa7edce94c0000000,
        0x2624da3ee0000000,
        0xa4864c0980000000,
        0xa2eb069ec8000000,
        0xa121617380000000,
        0x9f632c3400000000,
        0x9db5d28ae0000000,
        0x1c1eeb1fb0000000,
        0x9a3a0e8500000000,
        0x18ce839cf8000000,
        0x171e294a48000000,
        0x156d4d7f68000000,
        0x13bfb11f90000000,
        0x920517bd50000000,
        0x1009823800000000,
    ],
    [
        0x0000000000000000,
        0x58e45f3000000000,
        0x578b727240000000,
        0xd60f56b020000000,
        0x5443abe900000000,
        0xd2a5964480000000,
        0x50eb6c52b0000000,
        0x4f393c4390000000,
        0x4d507f9480000000,
        0xcbe38a8428000000,
        0xca10ea7920000000,
        0xc86b7238c0000000,
        0x46d09374b8000000,
        0x449924c000000000,
        0xc3715f62e8000000,
        0x41b21cfe20000000,
        0xc000a71a70000000,
        0xbe6acb1820000000,
        0xbcb77dca08000000,
        0xbb068a25d8000000,
        0xb95ec598e0000000,
        0xb7afb29740000000,
        0xb5e037d8d0000000,
        0x3431d63980000000,
        0x328a99cfa0000000,
        0x30e3908bf0000000,
        0x2f277bf250000000,
        0x2d4d8ffc80000000,
        0xabda000880000000,
        0x2a16603fc0000000,
        0xa86a1dce90000000,
        0xa6c2fac970000000,
        0xa4e2593040000000,
        0x2369e4f960000000,
        0x21a36e9e90000000,
        0x9ffc099620000000,
        0x1e57fa8b60000000,
        0x9ca5b08a70000000,
        0x9ab41a0e80000000,
        0x99130be300000000,
        0x979821d6b8000000,
        0x15e25d4d80000000,
        0x9412813b80000000,
        0x925ca8be00000000,
        0x10d580cc10000000,
    ],
    [
        0x0000000000000000,
        0x58e4600000000000,
        0xd819f246c0000000,
        0xd67bbead60000000,
        0xd48ec54100000000,
        0xd32c159648000000,
        0x517c0db628000000,
        0x4fb5993c40000000,
        0x4e0c820ff0000000,
        0x4c5458eaf0000000,
        0x4abebbc560000000,
        0x48fb7246e0000000,
        0x474d2126f0000000,
        0xc5aa3ff370000000,
        0x43f2eea0a0000000,
        0xc24736f180000000,
        0xc07e214e40000000,
        0x3ee62534e8000000,
        0xbcf177dc80000000,
        0xbb80568a28000000,
        0x39d1213a68000000,
        0xb80c7eca60000000,
        0x3657df9040000000,
        0x34ccc8eb20000000,
        0xb319f2b318000000,
        0xb126c6f780000000,
        0x2fbf8bbdf8000000,
        0x2df283b200000000,
        0xac1da00080000000,
        0xaa7fa67f00000000,
        0xa8b0d0ee80000000,
        0x2726b414e0000000,
        0xa587049650000000,
        0x23dfb3c9f0000000,
        0x2226136ea0000000,
        0xa067381320000000,
        0x9ed8680578000000,
        0x1d2aea4f78000000,
        0x9b738141a0000000,
        0x99ad098600000000,
        0x181ce7de28000000,
        0x1654a4baa0000000,
        0x94b404a050000000,
        0x12f1f8d5d0000000,
        0x1120ac0680000000,
    ],
    [
        0x0000000000000000,
        0x58e8000000000000,
        0xd8bd067c90000000,
        0xd6fb1bbeb0000000,
        0x5544fe13b0000000,
        0xd3a05c1598000000,
        0x51ebb81b70000000,
        0xd03d6a66c0000000,
        0xce8de37df0000000,
        0xcc7ae9c400000000,
        0xcb34214438000000,
        0xc984f246e0000000,
        0x47db8e9090000000,
        0x462ba5c010000000,
        0xc47b6d1160000000,
        0x42a3a32440000000,
        0xc1080f10a0000000,
        0xbf6c69dac8000000,
        0xbdb8c11780000000,
        0x3c01afa978000000,
        0xba512edec8000000,
        0x38a338e050000000,
        0xb6f4ba0818000000,
        0xb54f633718000000,
        0x3398e60d50000000,
        0xb1e8c16c70000000,
        0x30117e2f00000000,
        0xae8036be28000000,
        0x2cbff89800000000,
        0xaac0fd3400000000,
        0x292fde5e00000000,
        0x27b18b5a10000000,
        0xa6164b8248000000,
        0xa469302618000000,
        0xa2b834f648000000,
        0xa0e6173820000000,
        0x1f59a797f8000000,
        0x1da45aea50000000,
        0x9bd14e0500000000,
        0x9a3a0e84c0000000,
        0x9887c63040000000,
        0x96dd6b5b40000000,
        0x95359404a0000000,
        0x9353b81cc0000000,
        0x11d7421580000000,
    ],
];

// 2^(i/128) as (value, relative correction) pairs.
const EXP_TABLE: [[u64; 2]; 128] = [
    [0x3ff0000000000000, 0x0000000000000000],
    [0x3ff0163da9fb3335, 0x3c9b3b4f1a88bf6d],
    [0x3ff02c9a3e778061, 0xbc7160139cd8dc5c],
    [0x3ff04315e86e7f85, 0xbc905e7a108766d1],
    [0x3ff059b0d3158574, 0x3c8cd2523567f613],
    [0x3ff0706b29ddf6de, 0xbc8bce8023f98efa],
    [0x3ff0874518759bc8, 0x3c60f74e61e6c862],
    [0x3ff09e3ecac6f383, 0x3c90a3e45b33d398],
    [0x3ff0b5586cf9890f, 0x3c979aa65d837b6c],
    [0x3ff0cc922b7247f7, 0x3c8eb51a92fdeffb],
    [0x3ff0e3ec32d3d1a2, 0x3c3ebe3d702f9cd0],
    [0x3ff0fb66affed31b, 0xbc6a033489906e0b],
    [0x3ff11301d0125b51, 0xbc9556522a2fbd0e],
    [0x3ff12abdc06c31cc, 0xbc5080ef8c4eea55],
    [0x3ff1429aaea92de0, 0xbc91c923b9d5f416],
    [0x3ff15a98c8a58e51, 0x3c80d3e3e95c55af],
    [0x3ff172b83c7d517b, 0xbc801b15eaa59348],
    [0x3ff18af9388c8dea, 0xbc8f1ff055de323d],
    [0x3ff1a35beb6fcb75, 0x3c8b898c3f1353bf],
    [0x3ff1bbe084045cd4, 0xbc96d99c7611eb26],
    [0x3ff1d4873168b9aa, 0x3c9aecf73e3a2f5f],
    [0x3ff1ed5022fcd91d, 0xbc8fe782cb86389d],
    [0x3ff2063b88628cd6, 0x3c8a6f4144a6c38d],
    [0x3ff21f49917ddc96, 0x3c807a05b0e4047d],
    [0x3ff2387a6e756238, 0x3c968efde3a8a894],
    [0x3ff251ce4fb2a63f, 0x3c875e18f274487d],
    [0x3ff26b4565e27cdd, 0x3c80472b981fe7f2],
    [0x3ff284dfe1f56381, 0xbc96b87b3f71085d],
    [0x3ff29e9df51fdee1, 0x3c82f7e16d09ab31],
    [0x3ff2b87fd0dad990, 0xbc3d219b1a6fbffb],
    [0x3ff2d285a6e4030b, 0x3c8b3782720c0ab4],
    [0x3ff2ecafa93e2f56, 0x3c6e149289cecb8e],
    [0x3ff306fe0a31b715, 0x3c834d754db0abb5],
    [0x3ff32170fc4cd831, 0x3c864201e2ac744d],
    [0x3ff33c08b26416ff, 0x3c8fdd395dd3f849],
    [0x3ff356c55f929ff1, 0xbc86a3803b8e5b04],
    [0x3ff371a7373aa9cb, 0xbc924aedcc4b5068],
    [0x3ff38cae6d05d866, 0xbc9907f81b512d8e],
    [0x3ff3a7db34e59ff7, 0xbc71d1e83e9436d2],
    [0x3ff3c32dc313a8e5, 0xbc991919b3ce1b15],
    [0x3ff3dea64c123422, 0x3c859f48a72a4c6c],
    [0x3ff3fa4504ac801c, 0xbc9312607a28698a],
    [0x3ff4160a21f72e2a, 0xbc58a78f4817895a],
    [0x3ff431f5d950a897, 0xbc7c2c9b67499a1b],
    [0x3ff44e086061892d, 0x3c4363ed60c2ac11],
    [0x3ff46a41ed1d0057, 0x3c9666093b0664ee],
    [0x3ff486a2b5c13cd0, 0x3c6ecce1daa10379],
    [0x3ff4a32af0d7d3de, 0x3c93ff8e3f0f1230],
    [0x3ff4bfdad5362a27, 0x3c7690cebb7aafb0],
    [0x3ff4dcb299fddd0d, 0x3c931dbdeb54e076],
    [0x3ff4f9b2769d2ca7, 0xbc8f94340071a38e],
    [0x3ff516daa2cf6642, 0xbc87deccdc93a34a],
    [0x3ff5342b569d4f82, 0xbc78dec6bd0f3860],
    [0x3ff551a4ca5d920f, 0xbc861246ec7b5cf5],
    [0x3ff56f4736b527da, 0x3c93350518fdd78d],
    [0x3ff58d12d497c7fd, 0x3c7b98b72f8a9b05],
    [0x3ff5ab07dd485429, 0x3c9063e1e21c5409],
    [0x3ff5c9268a5946b7, 0x3c34c7855019c6ea],
    [0x3ff5e76f15ad2148, 0x3c9432e62b64c035],
    [0x3ff605e1b976dc09, 0xbc8ce44a6199769f],
    [0x3ff6247eb03a5585, 0xbc8c33c53bef4da8],
    [0x3ff6434634ccc320, 0xbc845378892be9ae],
    [0x3ff6623882552225, 0xbc93cedd78565858],
    [0x3ff68155d44ca973, 0x3c5710aa807e1964],
    [0x3ff6a09e667f3bcd, 0xbc93b3efbf5e2228],
    [0x3ff6c012750bdabf, 0xbc6a12ad8734b982],
    [0x3ff6dfb23c651a2f, 0xbc6367efb86da9ef],
    [0x3ff6ff7df9519484, 0xbc80dc3d54e08851],
    [0x3ff71f75e8ec5f74, 0xbc781f647e5a3ecf],
    [0x3ff73f9a48a58174, 0xbc86ee4ac08b7db0],
    [0x3ff75feb564267c9, 0xbc8619321e55e68a],
    [0x3ff780694fde5d3f, 0x3c909ccb5e09d4d2],
    [0x3ff7a11473eb0187, 0xbc7b32dcb94da51c],
    [0x3ff7c1ed0130c132, 0x3c94ecfd5467c06b],
    [0x3ff7e2f336cf4e62, 0x3c65ebe1abd66c54],
    [0x3ff80427543e1a12, 0xbc88a1c52fb3cf41],
    [0x3ff82589994cce13, 0xbc9369b6f13b3733],
    [0x3ff8471a4623c7ad, 0xbc805e843a19ff1e],
    [0x3ff868d99b4492ed, 0xbc94d450d872576e],
    [0x3ff88ac7d98a6699, 0x3c90ad675b0e8a00],
    [0x3ff8ace5422aa0db, 0x3c8db72fc1f0eab5],
    [0x3ff8cf3216b5448c, 0xbc65b6609cc5e7ff],
    [0x3ff8f1ae99157736, 0x3c7bf68359f35f43],
    [0x3ff9145b0b91ffc6, 0xbc93091fa71e3d82],
    [0x3ff93737b0cdc5e5, 0xbc5da9b88b6c1e28],
    [0x3ff95a44cbc8520f, 0xbc6c23f97c90b959],
    [0x3ff97d829fde4e50, 0xbc92434322f4f9aa],
    [0x3ff9a0f170ca07ba, 0xbc85ca6cd7668e4a],
    [0x3ff9c49182a3f090, 0x3c71affc2b91ce27],
    [0x3ff9e86319e32323, 0x3c6dd235e10a73bb],
    [0x3ffa0c667b5de565, 0xbc87c50422622262],
    [0x3ffa309bec4a2d33, 0x3c8b1c86e3e231d4],
    [0x3ffa5503b23e255d, 0xbc91bbd1d3bcbb15],
    [0x3ffa799e1330b358, 0x3c90cc319cee31d2],
    [0x3ffa9e6b5579fdbf, 0x3c8469846e735ab3],
    [0x3ffac36bbfd3f37a, 0xbc82dfcd978e9db4],
    [0x3ffae89f995ad3ad, 0x3c8c1a7792cb3386],
    [0x3ffb0e07298db666, 0xbc907b8f4ad1d9f9],
    [0x3ffb33a2b84f15fb, 0xbc55c3d956dcaeba],
    [0x3ffb59728de5593a, 0xbc90a40e3da6f640],
    [0x3ffb7f76f2fb5e47, 0xbc68d6f438ad9334],
    [0x3ffba5b030a1064a, 0xbc91eee26b588a35],
    [0x3ffbcc1e904bc1d2, 0x3c74ffd70a5fddcd],
    [0x3ffbf2c25bd71e09, 0xbc91bdfbfa9298ac],
    [0x3ffc199bdd85529c, 0x3c736eae30af0cb3],
    [0x3ffc40ab5fffd07a, 0x3c8ee3325c9ffd94],
    [0x3ffc67f12e57d14b, 0x3c84e08fd10959ac],
    [0x3ffc8f6d9406e7b5, 0x3c63cdaf384e1a67],
    [0x3ffcb720dcef9069, 0x3c676b2c6c921967],
    [0x3ffcdf0b555dc3fa, 0xbc808a1883ccb5d2],
    [0x3ffd072d4a07897c, 0xbc8fad5d3ffffa6e],
    [0x3ffd2f87080d89f2, 0xbc900dae3875a949],
    [0x3ffd5818dcfba487, 0x3c74a385a63d07a7],
    [0x3ffd80e316c98398, 0xbc82919e2040220f],
    [0x3ffda9e603db3285, 0x3c8e5a50d5c192ab],
    [0x3ffdd321f301b460, 0x3c843a59ac016b4b],
    [0x3ffdfc97337b9b5f, 0xbc82d52107b43e1f],
    [0x3ffe264614f5a129, 0xbc892ab93b470dc8],
    [0x3ffe502ee78b3ff6, 0x3c74b604603a88d3],
    [0x3ffe7a51fbc74c83, 0x3c83c5ec519d7271],
    [0x3ffea4afa2a490da, 0xbc8ff7128fd391f1],
    [0x3ffecf482d8e67f1, 0xbc8dae98e223747d],
    [0x3ffefa1bee615a27, 0x3c8ec3bc41aa2008],
    [0x3fff252b376bba97, 0x3c842b94c3a9eb32],
    [0x3fff50765b6e4540, 0x3c8a64a931d185ee],
    [0x3fff7bfdad9cbe14, 0xbc8e37bae43be3ed],
    [0x3fffa7c1819e90d8, 0x3c77893b4d91cd9d],
    [0x3fffd3c22b8f71f1, 0x3c5305c14160cc89],
];

// Per mantissa bucket: [high word of the log term << 32 | high word of the reciprocal, low part
// of the log term].
const LOG_TABLE: [[u64; 2]; 129] = [
    [0x000000003ff00000, 0x0000000000000000],
    [0x3f7fe02b3fefc07f, 0x3e1ac419e43f0dda],
    [0x3f8fc0b13fef81f8, 0xbe23c0fe070c179f],
    [0x3f97b90f3fef4466, 0xbe3e0a8ed755c02f],
    [0x3f9f82993fef07c2, 0x3e0cf0670099f1a3],
    [0x3fa39e833feecc08, 0xbe41804f1815c244],
    [0x3fa774533fee9132, 0x3e4d8cb9231189c5],
    [0x3fab42da3fee573b, 0xbe3773457c1ebb72],
    [0x3faf0a333fee1e1e, 0xbe3ff74e2ccf4146],
    [0x3fb165363fede5d7, 0xbdf5c84ae979dea4],
    [0x3fb341dc3fedae60, 0xbe5a79098bdb544a],
    [0x3fb51b0a3fed77b6, 0x3e3f061c61692f7a],
    [0x3fb6f0d43fed41d4, 0xbe5d46a50d1906c4],
    [0x3fb8c3423fed0cb6, 0xbe239cbaba14cd62],
    [0x3fba92693fecd857, 0x3e3a4adde564f46d],
    [0x3fbc5e553feca4b3, 0xbe50290e2e1a8a7a],
    [0x3fbe27083fec71c7, 0x3e5b8abcd97a7ab7],
    [0x3fbfec913fec3f8f, 0x3e5076faaeca8b94],
    [0x3fc0d77f3fec0e07, 0xbe6ccbdc69665a24],
    [0x3fc1b7293febdd2c, 0xbe62b424f6f5c1b2],
    [0x3fc295533febacf9, 0x3e6607fd51d3017c],
    [0x3fc371fd3feb7d6c, 0x3e6007a42e0ef3df],
    [0x3fc44d2a3feb4e82, 0x3e3996fe04cfa0c4],
    [0x3fc526e73feb2036, 0x3e43a1b5a0a2e63d],
    [0x3fc5ff2f3feaf287, 0x3e5853cab1e438a4],
    [0x3fc6d6103feac570, 0x3e69c67497235528],
    [0x3fc7ab8b3fea98ef, 0xbe56f791d6f20a52],
    [0x3fc87f9f3fea6d02, 0xbe62b7cd059bf998],
    [0x3fc9525b3fea41a4, 0x3e4cf456f476415b],
    [0x3fca23bc3fea16d4, 0xbdcd4a98e6c8eefa],
    [0x3fcaf3c73fe9ec8f, 0x3e5f406219ec6157],
    [0x3fcbc2883fe9c2d1, 0xbe1e93868cb00b40],
    [0x3fcc8ff63fe9999a, 0xbe5c32b0ef29f269],
    [0x3fcd5c213fe970e5, 0x3e60d3eee5e6e443],
    [0x3fce27073fe948b1, 0x3e678abcb9ba7aa2],
    [0x3fcef0af3fe920fb, 0x3e60f716d7a48746],
    [0x3fcfb9163fe8f9c2, 0x3e56af219d46a30b],
    [0x3fd040243fe8d302, 0x3e7b2d34bb56b68f],
    [0x3fd0a3253fe8acb9, 0x3e44e721dfbee7fa],
    [0x3fd1058c3fe886e6, 0xbe6728da8f33b032],
    [0x3fd1675d3fe86186, 0xbe545459d1fc6323],
    [0x3fd1c89a3fe83c97, 0x3e35a674bc6f457a],
    [0x3fd229423fe81818, 0x3e6de7bcc2d1214d],
    [0x3fd2895a3fe7f406, 0x3e47bd0d47bd6926],
    [0x3fd2e8e33fe7d05f, 0x3e7ab84788a70ba1],
    [0x3fd347de3fe7ad22, 0xbe7359e0a9aa6ea6],
    [0x3fd3a64b3fe78a4d, 0xbe24b5b3cdc6edd8],
    [0x3fd404303fe767dd, 0x3e6d4354086e85f7],
    [0x3fd4618d3fe745d1, 0x3e20e30f13e8af2f],
    [0x3fd4be613fe72428, 0xbe4511072e494b13],
    [0x3fd51aaf3fe702e0, 0xbe7e348174bd8c5b],
    [0x3fd576783fe6e1f7, 0x3e70d1574add28d3],
    [0x3fd5d1be3fe6c16c, 0xbe04fec2b5ee4b93],
    [0x3fd62c823fe6a13d, 0x3e7bae720753dba9],
    [0x3fd686c83fe68168, 0x3e77a6c533b110b5],
    [0x3fd6e0903fe661ec, 0xbe62ea2da539f1bf],
    [0x3fd739d93fe642c8, 0xbe42885bf2c630bd],
    [0x3fd792a73fe623fa, 0xbe7208ad3040f74d],
    [0x3fd7eaf93fe60581, 0x3e74e0ac89f92ea8],
    [0x3fd842d13fe5e75c, 0x3e443d18d2927070],
    [0x3fd89a343fe5c988, 0x3e3b050b6ad69f0d],
    [0x3fd8f1203fe5ac05, 0xbe6e64cd1630ef47],
    [0x3fd947953fe58ed2, 0xbe74f7ba18d16c8c],
    [0x3fd99d963fe571ed, 0x3e6a8bf0c3f5d585],
    [0xbfd269613fe55555, 0xbe5134d992783696],
    [0xbfd214453fe53909, 0x3e7bbc5229784364],
    [0xbfd1bf9a3fe51d08, 0x3e77296522c89570],
    [0xbfd16b5d3fe50150, 0x3e7d14c12b299048],
    [0xbfd117903fe4e5e1, 0x3e7b760771887184],
    [0xbfd0c42f3fe4cab9, 0x3e624f50ab07466e],
    [0xbfd0713a3fe4afd7, 0x3e7decaa928322d9],
    [0xbfd01eaf3fe4953a, 0x3e74764e6ae23044],
    [0xbfcf991b3fe47ae1, 0x3e64d313e5a09b79],
    [0xbfcef5af3fe460cc, 0xbe61373f8077bb84],
    [0xbfce530c3fe446f8, 0xbe6ff9c2748484a3],
    [0xbfcdb13d3fe42d66, 0x3e5f95bbd0655f6f],
    [0xbfcd10373fe41414, 0xbe6c99578ed6061e],
    [0xbfcc6ffa3fe3fb01, 0xbe577806732e3237],
    [0xbfcbd0893fe3e22d, 0x3e47c42a2bf10fed],
    [0xbfcb31db3fe3c996, 0x3e66290dc716311b],
    [0xbfca93ed3fe3b13b, 0x3e60dd4997243510],
    [0xbfc9f6c33fe3991c, 0x3e48f76adfeca7cd],
    [0xbfc95a5a3fe38138, 0xbe673dc04fc8a158],
    [0xbfc8beb03fe3698e, 0xbe5d9c7f39955aae],
    [0xbfc823c23fe3521d, 0x3e6eab971091232d],
    [0xbfc7898b3fe33ae4, 0xbe52a223679ef009],
    [0xbfc6f0113fe323e3, 0x3e6922a64158e0c6],
    [0xbfc6574f3fe30d19, 0x3e625cfb3193a69e],
    [0xbfc5bf423fe2f685, 0xbe55aa1d50fdc4dc],
    [0xbfc527e83fe2e026, 0x3e6ad7935301700f],
    [0xbfc4913b3fe2c9fb, 0xbe6cccec47f79263],
    [0xbfc3fb483fe2b405, 0x3e51336e105b0885],
    [0xbfc365fc3fe29e41, 0x3e6bfa9c4b741671],
    [0xbfc2d1613fe288b0, 0x3e6cde5fc18a4cdd],
    [0xbfc23d733fe27351, 0xbe4a49be40a47bad],
    [0xbfc1aa283fe25e22, 0xbe6b88fb7238dab1],
    [0xbfc117923fe24925, 0x3e6f760921086a1d],
    [0xbfc085953fe23456, 0xbe69678bc3621ce2],
    [0xbfbfe8983fe21fb8, 0xbe4cedde72caa542],
    [0xbfbec7393fe20b47, 0x3e467af78e5a2c07],
    [0xbfbda7203fe1f704, 0xbe58e10b8893e565],
    [0xbfbc88553fe1e2ef, 0x3e5390ee9645ca3c],
    [0xbfbb6acd3fe1cf07, 0xbe46d6a834f00afe],
    [0xbfba4e733fe1bb4a, 0x3e57d3929695b9c2],
    [0xbfb933593fe1a7b9, 0x3e415362cba90d0b],
    [0xbfb819853fe19454, 0xbe5bd0326a07078d],
    [0xbfb700d23fe18118, 0xbe25d580c1e8d9ef],
    [0xbfb5e9613fe16e07, 0xbe3d977a96fd4b35],
    [0xbfb4d30c3fe15b1e, 0x3e416fc839d147d2],
    [0xbfb3bdf53fe1485f, 0x3e441708f82856a0],
    [0xbfb2aa043fe135c8, 0x3e56ee3a36dd15e9],
    [0xbfb1973d3fe12359, 0xbe5051951794557e],
    [0xbfb085983fe11111, 0x3e5298719e5dd716],
    [0xbfaeea303fe0fef0, 0x3e3ffca44227ca4e],
    [0xbfaccb673fe0ecf5, 0xbe1bbb144f0c5eb6],
    [0xbfaaaefd3fe0db21, 0xbe387d7b098d4926],
    [0xbfa894a13fe0c971, 0x3e4ad818d332cbe8],
    [0xbfa67c973fe0b7e7, 0xbe44b52e7bd04186],
    [0xbfa466ae3fe0a681, 0x3e4af4871e9cdd7a],
    [0xbfa252ec3fe0953f, 0xbe43e3431b66b143],
    [0xbfa0415d3fe08421, 0x3e4d862efee3fa36],
    [0xbf9c63d03fe07326, 0xbe3b052a8a631fbb],
    [0xbf9849303fe0624e, 0xbe24645dcf45db83],
    [0xbf9432ab3fe05198, 0xbe22cc06204e64b7],
    [0xbf9020523fe04104, 0xbe3624d591d27c39],
    [0xbf88246e3fe03092, 0x3e271decb9779881],
    [0xbf8010543fe02041, 0xbe2d61f9984b78c6],
    [0xbf7007f53fe01010, 0xbe165620cd5f950e],
    [0x000000003fe00000, 0x0000000000000000],
];

#[cfg(test)]
mod tests {
    use super::*;

    // (input bits, expected bits) from the macOS x86_64 libm, mostly where other libms differ.
    fn check(f: fn(f64) -> f64, cases: &[(u64, u64)]) {
        for &(x, expected) in cases {
            let x = f64::from_bits(x);
            let actual = f(x);
            assert!(
                actual.to_bits() == expected
                    || (actual.is_nan() && f64::from_bits(expected).is_nan()),
                "f({x:e}) = {actual:e} ({:#018x}), expected {:e} ({expected:#018x})",
                actual.to_bits(),
                f64::from_bits(expected),
            );
        }
    }

    #[test]
    fn cos_of_minus_pi_over_three() {
        let x = -std::f64::consts::FRAC_PI_3;
        assert_eq!(x.to_bits(), 0xbff0c152382d7366);
        assert_eq!(cos(x).to_bits(), 0x3fdfffffffffffff);
        assert_eq!(cos(x) * 6.0, 2.9999999999999996);
    }

    #[test]
    fn sin_cos_tan() {
        check(
            sin,
            &[
                (0x3fee1c72b062b8fe, 0x3fe9dc3656c90a3b),
                (0xc0160b018d2b5a23, 0x3fe6550e70bd6fb8),
                (0x4000c152382d7365, 0x3febb67ae8584cac),
                (0xbff0c152382d7366, 0xbfebb67ae8584cab),
                (0xc10f9368c5bdf25b, 0xbfcba774ea286ba7),
                (0x4480f0cf064dd592, 0xbfeb453ab76bf397),
                (0x7fefffffffffffff, 0x3f7452fc98b34e96),
                (0x8000000000000000, 0x8000000000000000),
                (0x0000000000000001, 0x0000000000000001),
                (0x7ff0000000000000, 0xfff8000000000000),
            ],
        );
        check(
            cos,
            &[
                (0x3fee1c72b062b8fe, 0x3fe2d91b49838f09),
                (0xbff922625ee48f26, 0xbf19c2a817d15cfe),
                (0x411c63693c373c2f, 0x3fabd1055c885200),
                (0x4480f0cf064dd592, 0x3fe0be2cef01c8f4),
                (0x7e37e43c8800759c, 0xbfe2699022adc4c0),
                (0x8000000000000000, 0x3ff0000000000000),
            ],
        );
        check(
            tan,
            &[
                (0xbfe6cb34bb19adda, 0xbfeba229af31c498),
                (0xc015fdbbe9bba775, 0x3ff0000000000001),
                (0x3fe921fb54442d18, 0x3fefffffffffffff),
                (0x41282f58fd58b330, 0x3fe69d482693ac7e),
                (0x7e37e43c8800759c, 0x3ff6be411f37ac78),
            ],
        );
    }

    #[test]
    fn inverse_trigonometry() {
        check(
            atan,
            &[
                (0x3fe7857aad7394fe, 0x3fe448954e721b24),
                (0x3fefff9ea70e9620, 0x3fe921caa7816ed2),
                (0x3ff6d9b1b96ce128, 0x3feeb7c166fdfe3a),
                (0xbfdc7a4c4f1af4f0, 0xbfdacb4d0a1f447a),
                (0x3fe0000000000002, 0x3fddac670561bb52),
                (0x7ff0000000000000, 0x3ff921fb54442d18),
            ],
        );
        check(
            asin,
            &[
                (0xbfe73b67d1860b28, 0xbfe9ffeaa55d76d2),
                (0xbfdc57a37c69dfab, 0xbfdd5c8ccc23b0de),
                (0x3fe905bf671fc96c, 0x3fecbab35f2811f5),
                (0x3fe3333333333541, 0x3fe4978fa326a173),
                (0x3ff0000000000000, 0x3ff921fb54442d18),
                (0x4000000000000000, 0xfff8000000000000),
            ],
        );
        check(
            acos,
            &[
                (0xbfe4c378f68ea33c, 0x4002370ea7ced314),
                (0x3fe4d6833eca6ab8, 0x3feb92a46eb973d7),
                (0x3fefffffffff44ec, 0x3ecb5af503d4771f),
                (0x3feffffffffffda4, 0x3e98938fb37bc9e7),
                (0xbff0000000000000, 0x400921fb54442d18),
                (0x3ff0000000000000, 0x0000000000000000),
            ],
        );
    }

    #[test]
    fn atan2_values() {
        let cases: &[(u64, u64, u64)] = &[
            (0xbd436be9f11b4d2c, 0xc02923083f76042a, 0xc00921fb54442cff),
            (0xc3506eadbcdcf99e, 0x4046172505ea980a, 0xbff921fb54442d0d),
            (0xbfe4a85e1e816862, 0x4014a85e1e81685f, 0xbfbfd5ba9aac2f73),
            (0xff1451ea61942030, 0xfc4254cc9886ff30, 0xbff921fb54442d8b),
            (0x5cea77fbcd0571de, 0xdffe399f2613dba4, 0x400921fb54442d14),
            (0xb7154a0b9a6f115d, 0xb97dbe3a932b23b3, 0xc00921fb54441630),
            (0x0000000000000000, 0x8000000000000000, 0x400921fb54442d18),
            (0x8000000000000000, 0x0000000000000000, 0x8000000000000000),
            (0x8000000000000000, 0xbff0000000000000, 0xc00921fb54442d18),
            (0x7ff0000000000000, 0xfff0000000000000, 0x4002d97c7f3321d2),
            (0xfff0000000000000, 0x7ff0000000000000, 0xbfe921fb54442d18),
            (0x0000000000000001, 0x3ff0000000000000, 0x0000000000000001),
            (0x0000000000000001, 0xfff0000000000000, 0x400921fb54442d18),
            (0xbff0000000000000, 0x7ff0000000000000, 0x8000000000000000),
        ];
        for &(y, x, expected) in cases {
            let (y, x) = (f64::from_bits(y), f64::from_bits(x));
            assert_eq!(atan2(y, x).to_bits(), expected, "atan2({y:e}, {x:e})");
        }
        assert!(atan2(f64::NAN, 1.0).is_nan());
        assert!(atan2(1.0, f64::NAN).is_nan());
    }

    #[test]
    fn exp_log() {
        check(
            exp,
            &[
                (0xbfb9a0662d414b60, 0x3fecf3a8be66249f),
                (0x4078ae2c55279f38, 0x6389fd23329abf37),
                (0xc086257570c2d407, 0x000c0566ade44544),
                (0xbded0b3680f639b1, 0x3fefffffffe2f4c9),
                (0xbfe3333333333333, 0x3fe18fdd6b9604e4),
                (0x3ff0000000000000, 0x4005bf0a8b145769),
                (0x4086300000000000, 0x7ff0000000000000),
                (0xfff0000000000000, 0x0000000000000000),
            ],
        );
        check(
            log,
            &[
                (0x3fea2e01dab4e6fe, 0xbfc9b2356df0b2d3),
                (0x3ff0258e97faaf34, 0x3f82b16420d82e96),
                (0x40816f410af12cd0, 0x40194bf8f2c7a762),
                (0x3feffffffffffffe, 0xbcb0000000000000),
                (0x0000000000000001, 0xc0874385446d71c3),
                (0x0000000000000000, 0xfff0000000000000),
                (0xbff0000000000000, 0xfff8000000000000),
            ],
        );
    }
}

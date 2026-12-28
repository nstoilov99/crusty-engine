// What every generated file starts with, client or server: values and maths.
// Compiled into this crate and pasted into generated code (`include_str!`), so
// both sides of the library boundary agree on `Vec3` by construction.

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    #[inline(always)]
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    #[inline(always)]
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
}

impl core::ops::Add for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl core::ops::Sub for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl core::ops::Mul<f32> for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn mul(self, k: f32) -> Vec3 {
        Vec3::new(self.x * k, self.y * k, self.z * k)
    }
}
impl core::ops::Div<f32> for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn div(self, k: f32) -> Vec3 {
        Vec3::new(self.x / k, self.y / k, self.z / k)
    }
}
impl core::ops::Neg for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

// Not `f32::sin`: every system has its own, and `rustc` one more for numbers it
// knows, and they differ in the last bit. Plus and times are the same all over.
#[inline(always)]
pub fn sin(a: f32) -> f32 {
    wave(a, 0)
}
#[inline(always)]
pub fn cos(a: f32) -> f32 {
    wave(a, 1)
}
/// From here on the next `f32` is more than a full turn away, so no angle is
/// left: it counts as 0.
pub const FAR: f32 = 1e8;

/// The sine of `a` and `quarters` of a turn.
#[inline(always)]
fn wave(a: f32, quarters: i32) -> f32 {
    // Infinity becomes NaN.
    let a = if a.abs() < FAR { a } else { a * 0.0 };
    let (turned, sine, cosine) = waves(f64::from(a), |v| v);
    let quarter = (turned.to_bits() as i32).wrapping_add(quarters);
    let v = if quarter & 1 == 0 { sine } else { cosine };
    (if quarter & 2 == 0 { v } else { -v }) as f32
}

/// Takes full quarters of a turn from `a`, for one number or for several. Their
/// count is in the last bits of the first result, then come the sine and the
/// cosine of what is left. The numbers are those of musl's `sinf`, whose
/// mistake is at most 0.501 of the last bit.
#[inline(always)]
pub fn waves<T>(a: T, of: impl Fn(f64) -> T) -> (T, T, T)
where
    T: Copy + core::ops::Add<Output = T> + core::ops::Sub<Output = T> + core::ops::Mul<Output = T>,
{
    // Added to this, a number is rounded, and its last bits are those of an int.
    let round = of(6_755_399_441_055_744.0);
    let turned = a * of(core::f64::consts::FRAC_2_PI) + round;
    let n = turned - round;
    // In two parts, the first short enough to be exact times `n`.
    let x = a - n * of(1.570_796_310_901_641_8) - n * of(1.589_325_477_352_819_7e-8);
    let z = x * x;
    let w = z * z;
    let sine = of(-0.166_666_666_416_265_24)
        + z * of(0.008_333_329_385_889_463)
        + w * (of(-0.000_198_393_348_360_966_32) + z * of(0.000_002_718_311_493_989_822));
    let cosine = of(-0.499_999_997_251_031)
        + z * of(0.041_666_623_323_739_06)
        + w * (of(-0.001_388_676_377_460_993) + z * of(0.000_024_390_448_796_277_41));
    (turned, x * (of(1.0) + z * sine), of(1.0) + z * cosine)
}

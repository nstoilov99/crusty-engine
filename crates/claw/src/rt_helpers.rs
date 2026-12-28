pub type Entity = core::num::NonZeroU64;

impl core::fmt::Display for Vec3 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

#[inline(always)]
pub fn div(a: i32, b: i32) -> Option<i32> {
    if b == 0 { None } else { Some(a.wrapping_div(b)) }
}
#[inline(always)]
pub fn rem(a: i32, b: i32) -> Option<i32> {
    if b == 0 { None } else { Some(a.wrapping_rem(b)) }
}

// Not `f32::min` and `f32::max`: of two zeros, 0.0 and -0.0, those may give
// either, and the compiler chooses anew in every place. These give the second.
// Of a number and NaN both give the number.
#[inline(always)]
pub fn min(a: f32, b: f32) -> f32 {
    let least = if a < b { a } else { b };
    if b.is_nan() { a } else { least }
}
#[inline(always)]
pub fn max(a: f32, b: f32) -> f32 {
    let most = if a > b { a } else { b };
    if b.is_nan() { a } else { most }
}

// `rustc` calculates the sine of a number it knows itself, and not always to
// the same last bit. It finds out in some places and not in others.
#[inline(always)]
pub fn sin(a: f32) -> f32 {
    core::hint::black_box(a).sin()
}
#[inline(always)]
pub fn cos(a: f32) -> f32 {
    core::hint::black_box(a).cos()
}

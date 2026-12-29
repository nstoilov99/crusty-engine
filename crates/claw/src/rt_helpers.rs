pub type Entity = core::num::NonZeroU64;

impl core::fmt::Display for Vec3 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

/// What stopped a script. Handed back and not a panic: an exported game ends
/// with the first of those, and every script would pay for being ready to catch
/// one.
#[derive(Debug)]
pub struct Failure {
    pub line: u32,
    pub why: String,
}
/// What every function of a script gives. The box keeps it small.
pub type Run<T> = Result<T, Box<Failure>>;

#[cold]
#[inline(never)]
pub fn fail(line: u32, why: String) -> Box<Failure> {
    Box::new(Failure { line, why })
}

#[inline(always)]
pub fn div(a: i32, b: i32) -> Option<i32> {
    if b == 0 { None } else { Some(a.wrapping_div(b)) }
}
#[inline(always)]
pub fn rem(a: i32, b: i32) -> Option<i32> {
    if b == 0 { None } else { Some(a.wrapping_rem(b)) }
}
#[cold]
#[inline(never)]
pub fn by_zero(line: u32) -> Box<Failure> {
    fail(line, "divided by zero".into())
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

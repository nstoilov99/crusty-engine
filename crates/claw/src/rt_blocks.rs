// Values of several entities side by side, only ever compiled as generated
// code, for x86-64. The common operations name their vector instruction. Left
// to `rustc` they became one in some scripts and not in others.

use core::arch::x86_64::*;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// How many entities one block calculates at once.
pub const LANES: usize = 8;

/// What a type of the language is in a block.
pub trait Lanes: Copy {
    type One;
    /// From one place for each entity.
    /// # Safety
    /// All of them can be read.
    unsafe fn gather(at: impl Fn(usize) -> *const Self::One) -> Self;
    /// Back to one place for each entity.
    /// # Safety
    /// All of them can be written.
    unsafe fn scatter(self, at: impl Fn(usize) -> *mut Self::One);
    fn lane(&self, i: usize) -> Self::One;
    /// The same in every lane.
    fn of(v: Self::One) -> Self;
    /// `new` where `m` is true, `old` elsewhere.
    fn pick(m: Bools, new: Self, old: Self) -> Self;
}

#[inline(always)]
fn each<T>(f: impl FnMut(usize) -> T) -> [T; LANES] {
    core::array::from_fn(f)
}

type F = [__m128; 2];
type I = [__m128i; 2];

/// One instruction for each half. All of them are part of every x86-64.
macro_rules! both {
    ($f:ident, $a:expr) => {{
        let a = $a;
        unsafe { [$f(a[0]), $f(a[1])] }
    }};
    ($f:ident, $a:expr, $b:expr) => {{
        let (a, b) = ($a, $b);
        unsafe { [$f(a[0], b[0]), $f(a[1], b[1])] }
    }};
}

macro_rules! numbers {
    ($name:ident, $one:ty, $inner:ty, $four:ident) => {
        #[derive(Clone, Copy)]
        pub struct $name($inner);

        impl $name {
            #[inline(always)]
            fn new(v: [$one; LANES]) -> Self {
                Self(unsafe { core::mem::transmute::<[$one; LANES], $inner>(v) })
            }
            #[inline(always)]
            fn all(self) -> [$one; LANES] {
                unsafe { core::mem::transmute::<$inner, [$one; LANES]>(self.0) }
            }
            /// For what has no instruction of its own.
            #[inline(always)]
            fn map(self, f: impl Fn($one) -> $one) -> Self {
                let a = self.all();
                Self::new(each(|i| f(a[i])))
            }
            #[inline(always)]
            fn with(self, o: Self, f: impl Fn($one, $one) -> $one) -> Self {
                let (a, b) = (self.all(), o.all());
                Self::new(each(|i| f(a[i], b[i])))
            }
        }
        impl Lanes for $name {
            type One = $one;
            #[inline(always)]
            unsafe fn gather(at: impl Fn(usize) -> *const $one) -> Self {
                Self([
                    $four(*at(0), *at(1), *at(2), *at(3)),
                    $four(*at(4), *at(5), *at(6), *at(7)),
                ])
            }
            #[inline(always)]
            unsafe fn scatter(self, at: impl Fn(usize) -> *mut $one) {
                let a = self.all();
                for i in 0..LANES {
                    *at(i) = a[i];
                }
            }
            #[inline(always)]
            fn lane(&self, i: usize) -> $one {
                self.all()[i]
            }
            #[inline(always)]
            fn of(v: $one) -> Self {
                Self::new([v; LANES])
            }
            #[inline(always)]
            fn pick(m: Bools, new: Self, old: Self) -> Self {
                unsafe {
                    let (new, old) = (
                        core::mem::transmute::<$inner, F>(new.0),
                        core::mem::transmute::<$inner, F>(old.0),
                    );
                    let v = Bools::pick(m, Bools(new), Bools(old));
                    Self(core::mem::transmute::<F, $inner>(v.0))
                }
            }
        }
    };
}
numbers!(Floats, f32, F, _mm_setr_ps);
numbers!(Ints, i32, I, _mm_setr_epi32);

macro_rules! operator {
    ($trait:ident, $name:ident, $f:ident) => {
        impl core::ops::$trait for Floats {
            type Output = Self;
            #[inline(always)]
            fn $name(self, o: Self) -> Self {
                Self(both!($f, self.0, o.0))
            }
        }
    };
}
operator!(Add, add, _mm_add_ps);
operator!(Sub, sub, _mm_sub_ps);
operator!(Mul, mul, _mm_mul_ps);
operator!(Div, div, _mm_div_ps);

impl core::ops::Neg for Floats {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self(both!(_mm_xor_ps, self.0, Self::of(-0.0).0))
    }
}

/// Two numbers of twice the size, only for [`Floats::wave`].
#[derive(Clone, Copy)]
struct Two(__m128d);
macro_rules! two {
    ($trait:ident, $name:ident, $f:ident) => {
        impl core::ops::$trait for Two {
            type Output = Self;
            #[inline(always)]
            fn $name(self, o: Self) -> Self {
                Self(unsafe { $f(self.0, o.0) })
            }
        }
    };
}
two!(Add, add, _mm_add_pd);
two!(Sub, sub, _mm_sub_pd);
two!(Mul, mul, _mm_mul_pd);

/// The function of this name in `rt_core.rs`, for four.
#[inline(always)]
fn wave4(a: __m128, quarters: i32) -> __m128 {
    let two = |a: __m128| unsafe {
        let (turned, sine, cosine) = waves(Two(_mm_cvtps_pd(a)), |v| Two(_mm_set1_pd(v)));
        // The low half of each, for both halves.
        let quarter = _mm_shuffle_epi32::<0xa0>(_mm_castpd_si128(turned.0));
        let quarter = _mm_add_epi32(quarter, _mm_set1_epi32(quarters));
        let one = _mm_set1_epi32(1);
        let odd = _mm_castsi128_pd(_mm_cmpeq_epi32(_mm_and_si128(quarter, one), one));
        let v = _mm_or_pd(_mm_and_pd(odd, cosine.0), _mm_andnot_pd(odd, sine.0));
        let sign = _mm_castsi128_pd(_mm_slli_epi32::<30>(quarter));
        _mm_cvtpd_ps(_mm_xor_pd(v, _mm_and_pd(sign, _mm_set1_pd(-0.0))))
    };
    unsafe { _mm_movelh_ps(two(a), two(_mm_movehl_ps(a, a))) }
}

impl Floats {
    #[inline(always)]
    fn wave(self, quarters: i32) -> Self {
        let near = self.abs().lt(Self::of(FAR));
        let a = Self::pick(near, self, self * Self::of(0.0));
        Self(a.0.map(|a| wave4(a, quarters)))
    }
    #[inline(always)]
    pub fn sqrt(self) -> Self {
        Self(both!(_mm_sqrt_ps, self.0))
    }
    #[inline(always)]
    pub fn sin(self) -> Self {
        self.wave(0)
    }
    #[inline(always)]
    pub fn cos(self) -> Self {
        self.wave(1)
    }
    #[inline(always)]
    pub fn rem(self, o: Self, m: Bools) -> Self {
        let (a, b) = (self.all(), o.all());
        Self::new(each(|i| if m.lane(i) { a[i] % b[i] } else { a[i] }))
    }
    /// The instruction for this is not part of every x86-64.
    #[inline(always)]
    pub fn floor(self) -> Self {
        let cut = Ints(both!(_mm_cvttps_epi32, self.0)).to_floats();
        let down = Self::pick(cut.gt(self), cut - Self::of(1.0), cut);
        // Of -0.0 it is -0.0. From 2^23 on there are only whole numbers.
        let down = Bools(down.0) | (Bools(self.0) & Bools(Self::of(-0.0).0));
        Self::pick(self.abs().lt(Self::of(8_388_608.0)), Self(down.0), self)
    }
    #[inline(always)]
    pub fn abs(self) -> Self {
        Self(both!(_mm_andnot_ps, Self::of(-0.0).0, self.0))
    }
    // Not `_mm_min_ps`: `rustc` 1.100.1 may swap its sides, and then it gives
    // the other one of two zeros. This is as fast.
    #[inline(always)]
    pub fn min(self, o: Self) -> Self {
        self.with(o, min)
    }
    #[inline(always)]
    pub fn max(self, o: Self) -> Self {
        self.with(o, max)
    }
    #[inline(always)]
    pub fn to_ints(self) -> Ints {
        let a = self.all();
        Ints::new(each(|i| a[i] as i32))
    }
    #[inline(always)]
    pub fn eq(self, o: Self) -> Bools {
        Bools(both!(_mm_cmpeq_ps, self.0, o.0))
    }
    #[inline(always)]
    pub fn ne(self, o: Self) -> Bools {
        Bools(both!(_mm_cmpneq_ps, self.0, o.0))
    }
    #[inline(always)]
    pub fn lt(self, o: Self) -> Bools {
        Bools(both!(_mm_cmplt_ps, self.0, o.0))
    }
    #[inline(always)]
    pub fn le(self, o: Self) -> Bools {
        Bools(both!(_mm_cmple_ps, self.0, o.0))
    }
    #[inline(always)]
    pub fn gt(self, o: Self) -> Bools {
        o.lt(self)
    }
    #[inline(always)]
    pub fn ge(self, o: Self) -> Bools {
        o.le(self)
    }
}

impl Ints {
    #[inline(always)]
    pub fn wrapping_add(self, o: Self) -> Self {
        Self(both!(_mm_add_epi32, self.0, o.0))
    }
    #[inline(always)]
    pub fn wrapping_sub(self, o: Self) -> Self {
        Self(both!(_mm_sub_epi32, self.0, o.0))
    }
    #[inline(always)]
    pub fn wrapping_mul(self, o: Self) -> Self {
        self.with(o, i32::wrapping_mul)
    }
    #[inline(always)]
    pub fn wrapping_neg(self) -> Self {
        Self::of(0).wrapping_sub(self)
    }
    #[inline(always)]
    pub fn wrapping_abs(self) -> Self {
        self.map(i32::wrapping_abs)
    }
    #[inline(always)]
    pub fn min(self, o: Self) -> Self {
        Self::pick(self.lt(o), self, o)
    }
    #[inline(always)]
    pub fn max(self, o: Self) -> Self {
        Self::pick(self.gt(o), self, o)
    }
    #[inline(always)]
    pub fn to_floats(self) -> Floats {
        Floats(both!(_mm_cvtepi32_ps, self.0))
    }
    /// `None` if a lane of `m` divides by zero.
    #[inline(always)]
    pub fn div(self, o: Self, m: Bools) -> Option<Self> {
        self.divided(o, m, div)
    }
    #[inline(always)]
    pub fn rem(self, o: Self, m: Bools) -> Option<Self> {
        self.divided(o, m, rem)
    }
    #[inline(always)]
    fn divided(self, o: Self, m: Bools, by: impl Fn(i32, i32) -> Option<i32>) -> Option<Self> {
        if (m & o.eq(Self::of(0))).any() {
            return None;
        }
        let (a, b) = (self.all(), o.all());
        let one = |i: usize| if m.lane(i) { by(a[i], b[i]) } else { None };
        Some(Self::new(each(|i| one(i).unwrap_or(0))))
    }
    #[inline(always)]
    pub fn eq(self, o: Self) -> Bools {
        Bools(both!(_mm_castsi128_ps, both!(_mm_cmpeq_epi32, self.0, o.0)))
    }
    #[inline(always)]
    pub fn ne(self, o: Self) -> Bools {
        !self.eq(o)
    }
    #[inline(always)]
    pub fn lt(self, o: Self) -> Bools {
        o.gt(self)
    }
    #[inline(always)]
    pub fn gt(self, o: Self) -> Bools {
        Bools(both!(_mm_castsi128_ps, both!(_mm_cmpgt_epi32, self.0, o.0)))
    }
    #[inline(always)]
    pub fn le(self, o: Self) -> Bools {
        !self.gt(o)
    }
    #[inline(always)]
    pub fn ge(self, o: Self) -> Bools {
        !o.gt(self)
    }
}

/// All bits or none in each lane, as a comparison leaves them.
#[derive(Clone, Copy)]
pub struct Bools(F);

impl Lanes for Bools {
    type One = bool;
    #[inline(always)]
    unsafe fn gather(at: impl Fn(usize) -> *const bool) -> Self {
        Ints::new(each(|i| i32::from(*at(i)))).ne(Ints::of(0))
    }
    #[inline(always)]
    unsafe fn scatter(self, at: impl Fn(usize) -> *mut bool) {
        for i in 0..LANES {
            *at(i) = self.lane(i);
        }
    }
    #[inline(always)]
    fn lane(&self, i: usize) -> bool {
        Floats(self.0).all()[i].to_bits() != 0
    }
    #[inline(always)]
    fn of(v: bool) -> Self {
        Self(Floats::of(f32::from_bits(if v { !0 } else { 0 })).0)
    }
    #[inline(always)]
    fn pick(m: Bools, new: Self, old: Self) -> Self {
        (m & new) | Self(both!(_mm_andnot_ps, m.0, old.0))
    }
}
impl Bools {
    #[inline(always)]
    pub fn any(self) -> bool {
        let [a, b] = both!(_mm_movemask_ps, self.0);
        a | b != 0
    }
    /// One or two, or nobody.
    #[inline(always)]
    pub fn few(self) -> bool {
        let [a, b] = both!(_mm_movemask_ps, self.0);
        let first = a | b << 4;
        // Each step takes one away.
        let second = first & first.wrapping_sub(1);
        second & second.wrapping_sub(1) == 0
    }
    #[inline(always)]
    pub fn all(self) -> bool {
        let [a, b] = both!(_mm_movemask_ps, self.0);
        a & b == 0b1111
    }
    #[inline(always)]
    pub fn eq(self, o: Self) -> Self {
        !self.ne(o)
    }
    #[inline(always)]
    pub fn ne(self, o: Self) -> Self {
        Self(both!(_mm_xor_ps, self.0, o.0))
    }
}
impl core::ops::BitAnd for Bools {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, o: Self) -> Self {
        Self(both!(_mm_and_ps, self.0, o.0))
    }
}
impl core::ops::BitOr for Bools {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, o: Self) -> Self {
        Self(both!(_mm_or_ps, self.0, o.0))
    }
}
impl core::ops::Not for Bools {
    type Output = Self;
    #[inline(always)]
    fn not(self) -> Self {
        self.ne(Self::of(true))
    }
}

/// The same maths as [`Vec3`], operation by operation.
#[derive(Clone, Copy)]
pub struct Vec3s {
    pub x: Floats,
    pub y: Floats,
    pub z: Floats,
}

impl Lanes for Vec3s {
    type One = Vec3;
    #[inline(always)]
    unsafe fn gather(at: impl Fn(usize) -> *const Vec3) -> Self {
        // `x` and `y` of one entity lie together and are read together.
        let two = |i| _mm_castsi128_ps(_mm_loadl_epi64(at(i).cast()));
        let four = |i| {
            let (a, b) = (
                _mm_movelh_ps(two(i), two(i + 1)),
                _mm_movelh_ps(two(i + 2), two(i + 3)),
            );
            (_mm_shuffle_ps::<0x88>(a, b), _mm_shuffle_ps::<0xdd>(a, b))
        };
        let ((x, y), (x2, y2)) = (four(0), four(4));
        let z = Floats::gather(|i| &raw const (*at(i)).z);
        Self::new(Floats([x, x2]), Floats([y, y2]), z)
    }
    #[inline(always)]
    unsafe fn scatter(self, at: impl Fn(usize) -> *mut Vec3) {
        for (h, i) in [(0, 0), (1, 4)] {
            let (x, y) = (self.x.0[h], self.y.0[h]);
            for (v, i) in [(_mm_unpacklo_ps(x, y), i), (_mm_unpackhi_ps(x, y), i + 2)] {
                _mm_storel_epi64(at(i).cast(), _mm_castps_si128(v));
                let v = _mm_movehl_ps(v, v);
                _mm_storel_epi64(at(i + 1).cast(), _mm_castps_si128(v));
            }
        }
        self.z.scatter(|i| &raw mut (*at(i)).z);
    }
    #[inline(always)]
    fn lane(&self, i: usize) -> Vec3 {
        Vec3::new(self.x.lane(i), self.y.lane(i), self.z.lane(i))
    }
    #[inline(always)]
    fn of(v: Vec3) -> Self {
        Self::new(Floats::of(v.x), Floats::of(v.y), Floats::of(v.z))
    }
    #[inline(always)]
    fn pick(m: Bools, new: Self, old: Self) -> Self {
        Self::new(
            Floats::pick(m, new.x, old.x),
            Floats::pick(m, new.y, old.y),
            Floats::pick(m, new.z, old.z),
        )
    }
}
impl Vec3s {
    #[inline(always)]
    pub fn new(x: Floats, y: Floats, z: Floats) -> Self {
        Self { x, y, z }
    }
    #[inline(always)]
    pub fn length(self) -> Floats {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    #[inline(always)]
    pub fn eq(self, o: Self) -> Bools {
        self.x.eq(o.x) & self.y.eq(o.y) & self.z.eq(o.z)
    }
    #[inline(always)]
    pub fn ne(self, o: Self) -> Bools {
        !self.eq(o)
    }
}
impl core::ops::Add for Vec3s {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl core::ops::Sub for Vec3s {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl core::ops::Mul<Floats> for Vec3s {
    type Output = Self;
    #[inline(always)]
    fn mul(self, k: Floats) -> Self {
        Self::new(self.x * k, self.y * k, self.z * k)
    }
}
impl core::ops::Div<Floats> for Vec3s {
    type Output = Self;
    #[inline(always)]
    fn div(self, k: Floats) -> Self {
        Self::new(self.x / k, self.y / k, self.z / k)
    }
}
impl core::ops::Neg for Vec3s {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

/// Whether a block can start at row `i`: all of them are started, run this
/// script, and their fields lie next to each other.
/// # Safety
/// `i` is a row of `b`.
#[inline(always)]
pub unsafe fn in_a_row(b: &Batch, i: usize) -> bool {
    if b.len - i < LANES {
        return false;
    }
    let row = b.rows.add(i);
    let first = Row::word(&Row::new(0, b.script, STARTED, (*row).slot));
    let mut other = 0;
    for j in 0..LANES {
        other |= Row::word(row.add(j)) ^ first.wrapping_add(j as u64 * Row::NEXT_SLOT);
    }
    other == 0
}

/// # Safety
/// `i` is a row of `b`.
#[inline(always)]
pub unsafe fn position(b: &Batch, i: usize) -> *mut Vec3 {
    b.positions.add(i * b.stride) as *mut Vec3
}

/// Counts and writes down who moved, as `update` does for one row.
/// # Safety
/// `b` has a block at row `i`.
#[inline(always)]
pub unsafe fn block_moved(b: &Batch, i: usize, mut movers: usize, moved: Bools) -> usize {
    if movers == i && moved.all() {
        return movers + LANES;
    }
    if !moved.any() {
        if movers == i {
            everybody(b, i);
        }
        return movers;
    }
    for j in 0..LANES {
        if movers != i + j {
            *b.moved.add(movers) = (*b.rows.add(i + j)).entity;
        } else if !moved.lane(j) {
            everybody(b, i + j);
        }
        movers += moved.lane(j) as usize;
    }
    movers
}

/// So many calls do not try blocks after one in which none was worth it.
const REST: u32 = 15;
/// So many times more rows go one by one after each block that was not worth it.
const LONGER: usize = 4;
/// So many good blocks one after the other, and that starts from the beginning.
const TRUSTED: u32 = 4;

/// How many calls will still not try.
static PAUSE: AtomicU32 = AtomicU32::new(0);

/// Runs all rows, and gives how far it came and how many have moved. It goes
/// from block to block for as long as they are good, and then on for some rows
/// as every script does.
///
/// Entities that seldom go together should not pay for trying it, nor those
/// with little to do. That is what the three numbers above are for.
///
/// `rows` is the function of that name in the script. `block` runs the eight
/// from a row on: who moved, and whether it was worth it. If it gives up,
/// nothing has happened.
/// # Safety
/// `b` is what the engine handed over.
#[inline(always)]
pub unsafe fn run(
    b: &Batch,
    rows: impl Fn(usize, usize, u32, usize) -> (usize, usize),
    block: impl Fn(usize) -> Option<(Bools, bool)>,
) -> (usize, usize) {
    let pause = PAUSE.load(Relaxed);
    if pause > 0 {
        PAUSE.store(pause - 1, Relaxed);
        return rows(0, b.len, 0, 0);
    }
    let (mut i, mut movers) = (0, 0);
    let (mut wait, mut works, mut in_line) = (LANES, false, 0);
    while i < b.len {
        let mut singles = LANES;
        if in_a_row(b, i) {
            if let Some((moved, worth_it)) = block(i) {
                movers = block_moved(b, i, movers, moved);
                i += LANES;
                if worth_it {
                    in_line += 1;
                    if in_line == TRUSTED {
                        wait = LANES;
                    }
                    if !works {
                        works = true;
                        PAUSE.store(0, Relaxed);
                    }
                    continue;
                }
            }
            if !works {
                PAUSE.store(REST, Relaxed);
            }
            in_line = 0;
            singles = wait;
            wait *= LONGER;
        }
        if i < b.len {
            let until = b.len.min(i + singles);
            let done;
            (done, movers) = rows(i, until, (*b.rows.add(i)).slot, movers);
            if done < until {
                return (done, movers);
            }
            i = done;
        }
    }
    (i, movers)
}

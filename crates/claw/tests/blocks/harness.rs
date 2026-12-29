// Pasted behind a compiled script. Runs it twice on the same made-up worlds,
// one row per call and all rows in one, and compares everything they leave.

type Said = Vec<(u64, u32, String)>;
type Ctx = *mut core::ffi::c_void;

unsafe extern "C" fn on_position(_: Ctx, _: u64) -> *const Vec3 {
    core::ptr::null()
}
unsafe extern "C" fn on_find(_: Ctx, _: *const u8, _: usize) -> u64 {
    0
}
unsafe extern "C" fn on_print(ctx: Ctx, entity: u64, text: *const u8, len: usize) {
    on_failed(ctx, entity, 0, text, len)
}
unsafe extern "C" fn on_failed(ctx: Ctx, entity: u64, line: u32, text: *const u8, len: usize) {
    let text = String::from_utf8_lossy(core::slice::from_raw_parts(text, len));
    (*ctx.cast::<Said>()).push((entity, line, text.into_owned()));
}

struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    fn float(&mut self, wild: bool) -> f32 {
        let special = [0.0, -0.0, 1.0, f32::NAN, f32::INFINITY, 3e38, 1e-40];
        match self.below(20) as usize {
            i if wild && i < special.len() => special[i],
            _ => self.below(20001) as f32 / 1000.0 - 10.0,
        }
    }
}

const SCRIPT: u16 = 4;
/// Floats from one position to the next.
const STRIDE: usize = 10;

impl Clone for State {
    fn clone(&self) -> Self {
        // SAFETY: only numbers.
        unsafe { core::ptr::read(self) }
    }
}

#[derive(Clone)]
struct World {
    rows: Vec<Row>,
    positions: Vec<f32>,
    states: Vec<State>,
}

impl World {
    fn new(r: &mut Random) -> Self {
        let n = 1 + r.below(300) as usize;
        // Strange numbers, rows that cannot run in a block, fields that differ.
        let (wild, messy, differ) = (r.below(2) == 0, r.below(2) == 0, r.below(2) == 0);
        let mut slots: Vec<u32> = (0..n as u32).collect();
        if messy {
            slots.swap(r.below(n as u64) as usize, r.below(n as u64) as usize);
        }
        let mut rows = Vec::new();
        for (i, slot) in slots.into_iter().enumerate() {
            let odd = if messy { r.below(80) } else { 9 };
            // The slots of another script are places among other fields.
            let (script, slot) = if odd == 0 {
                (SCRIPT + 1, slot + (r.below(2) << 30) as u32)
            } else {
                (SCRIPT, slot)
            };
            let flags = match odd {
                1 => 0,
                2 => STARTED | STOPPED,
                _ => STARTED,
            };
            rows.push(Row::new(1000 + i as u64, script, flags, slot));
        }
        let mut states = Vec::new();
        for _ in 0..n {
            let mut s = State::new().unwrap();
            (s.f_a, s.f_b) = (r.float(wild), r.float(wild));
            s.f_v = Vec3::new(r.float(wild), r.float(wild), r.float(wild));
            if differ {
                (s.f_n, s.f_left) = (r.below(9) as i32 - 2, r.below(14) as i32 - 3);
                s.f_on = r.below(2) == 0;
            }
            states.push(s);
        }
        let positions = (0..n * STRIDE).map(|_| r.float(wild)).collect();
        Self {
            rows,
            positions,
            states,
        }
    }

    /// One frame as the engine runs it, `most` rows in a call. Who moved, and
    /// what was said.
    fn run(&mut self, dt: f32, most: usize) -> (Vec<u64>, Said) {
        let (mut movers, mut said) = (Vec::new(), Said::new());
        let ctx = (&raw mut said).cast();
        let seen = [Seen::NONE; SEEN];
        let mut host = Host {
            ctx,
            position: on_position,
            find: on_find,
            print: on_print,
            failed: on_failed,
            seen,
        };
        let (mut moved, mut moved_len) = ([0u64; 300], 0);
        let mut from = 0;
        while from < self.rows.len() {
            let row = self.rows[from];
            if row.flags & STOPPED != 0 || row.script != SCRIPT {
                from += 1;
                continue;
            }
            let b = Batch {
                rows: unsafe { self.rows.as_mut_ptr().add(from) },
                len: (self.rows.len() - from).min(most),
                positions: unsafe { self.positions.as_mut_ptr().add(from * STRIDE) }.cast(),
                stride: STRIDE * 4,
                states: self.states.as_mut_ptr().cast(),
                script: SCRIPT,
                dt,
                moved: moved.as_mut_ptr(),
                moved_len: &raw mut moved_len,
                host: &raw mut host,
            };
            let ran = unsafe { update(&b) };
            if moved_len == ran {
                movers.extend(self.rows[from..from + ran].iter().map(|r| r.entity));
            } else {
                movers.extend(&moved[..moved_len]);
            }
            from += ran;
        }
        (movers, said)
    }

    /// Everything as bits. One NaN is as good as another.
    fn bits(&self) -> Vec<u32> {
        let float = |f: &f32| if f.is_nan() { u32::MAX } else { f.to_bits() };
        let mut out: Vec<u32> = self.positions.iter().map(float).collect();
        out.extend(self.rows.iter().map(|r| u32::from(r.flags)));
        for s in &self.states {
            out.extend([s.f_a, s.f_b, s.f_v.x, s.f_v.y, s.f_v.z].iter().map(float));
            out.extend([s.f_n as u32, s.f_left as u32, u32::from(s.f_on)]);
        }
        out
    }
}

static BLOCKS_DONE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

fn main() {
    let mut failures = 0;
    for seed in 1..=4000u64 {
        let mut r = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        r.below(1);
        let mut single = World::new(&mut r);
        let mut blocks = single.clone();
        for frame in 0..3 {
            let dt = [0.0, 1.0 / 60.0, 0.125][r.below(3) as usize];
            let (one, all) = (single.run(dt, 1), blocks.run(dt, 300));
            assert_eq!(
                one, all,
                "seed {seed}, frame {frame}: who moved, or what was said"
            );
            assert!(
                single.bits() == blocks.bits(),
                "seed {seed}, frame {frame}: values"
            );
            // Only `failed` gives a line.
            for (entity, ..) in one.1.iter().filter(|said| said.1 > 0) {
                let row = single.rows.iter().find(|r| r.entity == *entity);
                let stopped = row.is_some_and(|r| r.flags & STOPPED != 0);
                assert!(stopped, "seed {seed}, frame {frame}: failed and goes on");
                failures += 1;
            }
        }
    }
    println!(
        "{failures} {}",
        BLOCKS_DONE.load(core::sync::atomic::Ordering::Relaxed)
    );
}

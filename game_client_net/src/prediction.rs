//! Client-side prediction and reconciliation (M6 D4).
//!
//! Owns the input sequence space: one seq per fixed prediction step, stepped
//! with the same `game_shared::motion` controller and collision content as
//! the server. `OwnStateAck` events reconcile — matching acks just trim the
//! record buffer; mispredictions reset to server state and replay unacked
//! inputs, with the positional jump absorbed by a decaying visual offset.

use game_shared::border::Walls;
use game_shared::collision::ChunkStore;
use game_shared::motion::{self, MotionConfig, MotionState, MoveIntent, MOVE_DT};
use game_shared::net::protocol::ClientInput;
use game_shared::net::schema::MAX_UNANSWERED;
use glam::Vec3;
use std::collections::VecDeque;
use std::sync::Arc;

/// Catch-up cap per frame; excess accumulated time is dropped (hitch, not
/// spiral).
const MAX_CATCHUP_STEPS: u32 = 5;
/// Reconciliation tolerances (plan D4): 1 cm position, 0.1 rad yaw.
const POS_EPSILON: f32 = 0.01;
const YAW_EPSILON: f32 = 0.1;
/// Visual error offset decays to ~zero in about this long.
const ERROR_DECAY_SECS: f32 = 0.2;

struct Record {
    seq: u32,
    intent: MoveIntent,
    /// Predicted state *after* applying `intent`.
    state: MotionState,
}

/// How an acknowledgement compared with the prediction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AckCheck {
    /// Whether it answered an input that was still open. Otherwise the server
    /// moved the player on without one, or is more than `MAX_UNANSWERED` behind,
    /// and the newest state is compared.
    pub on_record: bool,
    /// How far beside the answer the prediction for that input was, in metres.
    pub error: f32,
    /// How far the newest predicted position moved, if it was corrected.
    pub jump: Option<f32>,
}

impl AckCheck {
    /// The position error: whichever of the two is more. Off the record `error` is no such
    /// thing. It is the way from an old answer to the newest state, which grows with the
    /// delay.
    pub fn off(&self) -> f32 {
        let jump = self.jump.unwrap_or(0.0);
        match self.on_record {
            true => self.error.max(jump),
            false => jump,
        }
    }
}

pub struct Prediction {
    cfg: MotionConfig,
    /// Prediction's own collision store (independent of the render/streaming
    /// `CollisionWorld`), with the cooked greybox content.
    store: Arc<ChunkStore>,
    /// Of the zone that one plays in, if it has borders.
    walls: Option<Walls>,
    /// Sequence-space epoch from the server; `None` until the first ack.
    epoch: Option<u32>,
    next_seq: u32,
    state: Option<MotionState>,
    /// State before the newest fixed step; the render pose interpolates
    /// prev → state by the accumulator fraction so 20 Hz steps don't
    /// stair-step at display rate.
    prev_state: Option<MotionState>,
    records: VecDeque<Record>,
    accumulator: f32,
    /// Visual-only offset added to the predicted pose, absorbing
    /// reconciliation snaps; decays over `ERROR_DECAY_SECS`.
    error_offset: Vec3,
    /// Jump press latched until a prediction step consumes it.
    pending_jump: bool,
    /// A stop sample (zero move) is still owed to the server.
    stop_pending: bool,
    /// M7 D5: dead freezes prediction (no steps, no input samples) on the
    /// authoritative corpse state; respawn arrives as an epoch bump.
    alive: bool,
}

impl Prediction {
    pub fn new(store: Arc<ChunkStore>) -> Self {
        Self {
            cfg: MotionConfig::default(),
            store,
            walls: None,
            epoch: None,
            next_seq: 1,
            state: None,
            prev_state: None,
            records: VecDeque::new(),
            accumulator: 0.0,
            error_offset: Vec3::ZERO,
            pending_jump: false,
            stop_pending: false,
            alive: true,
        }
    }

    /// Those that the server has for this player now, to be given before its answers are.
    pub fn set_walls(&mut self, walls: Option<&Walls>) {
        self.walls = walls.cloned();
    }

    /// One step as the server takes it.
    fn step(&self, state: &MotionState, intent: &MoveIntent) -> MotionState {
        let hold = |from, to| match &self.walls {
            Some(walls) => walls.hold(from, to),
            None => to,
        };
        motion::step_within(&self.cfg, state, intent, &self.store, hold)
    }

    /// Predicted pose for the local player entity: `(pos, yaw)` with the
    /// visual error offset applied, interpolated between the last two fixed
    /// steps by the accumulator fraction. `None` until the first ack seeds
    /// state.
    pub fn visual_pose(&self) -> Option<([f32; 3], f32)> {
        let s = self.state.as_ref()?;
        let (pos, yaw) = self.lerped_pose(s);
        Some(((pos + self.error_offset).to_array(), yaw))
    }

    /// Controller-state sample for animation derivation (ADR 0002): velocity
    /// and grounded from the newest fixed step. `None` until the first ack
    /// seeds state.
    pub fn anim_motion(&self) -> Option<([f32; 3], bool)> {
        self.state.as_ref().map(|s| (s.vel.to_array(), s.grounded))
    }

    /// Authoritative own-row alive flag (M7 D5); `true` before the first ack.
    pub fn alive(&self) -> bool {
        self.alive
    }

    fn lerped_pose(&self, s: &MotionState) -> (Vec3, f32) {
        match &self.prev_state {
            Some(p) => {
                let alpha = (self.accumulator / MOVE_DT).clamp(0.0, 1.0);
                (
                    p.pos.lerp(s.pos, alpha),
                    p.yaw + angle_diff(s.yaw, p.yaw) * alpha,
                )
            }
            None => (s.pos, s.yaw),
        }
    }

    /// Authoritative own-row state (replication IS the ack). An epoch change
    /// restarts the sequence space; otherwise trim acked records and check
    /// the prediction made at `seq` against the server's result. `None` when
    /// there was nothing to compare: a new epoch, or a corpse.
    #[allow(clippy::too_many_arguments)]
    pub fn on_ack(
        &mut self,
        epoch: u32,
        seq: u32,
        pos: [f32; 3],
        vel: [f32; 3],
        yaw: f32,
        grounded: bool,
        alive: bool,
    ) -> Option<AckCheck> {
        let server = MotionState {
            pos: Vec3::from(pos),
            vel: Vec3::from(vel),
            yaw,
            grounded,
            ground_ref: None,
        };
        self.alive = alive;
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.next_seq = 1;
            self.records.clear();
            self.accumulator = 0.0;
            self.error_offset = Vec3::ZERO;
            self.state = Some(server);
            self.prev_state = None;
            return None;
        }
        if !alive {
            // Death snap: the server row is inert until respawn — freeze on
            // the corpse state and discard everything in flight.
            self.records.clear();
            self.accumulator = 0.0;
            self.pending_jump = false;
            self.stop_pending = false;
            self.error_offset = Vec3::ZERO;
            self.state = Some(server);
            self.prev_state = None;
            return None;
        }
        let Some(state) = self.state else {
            self.state = Some(server);
            self.prev_state = None;
            return None;
        };

        // Drop records the server has consumed, keeping the prediction that
        // corresponds to this ack. If none matches (idle freeze: seq stays
        // put while the server may still simulate), compare the live state.
        let mut predicted = state;
        let mut on_record = false;
        while let Some(front) = self.records.front() {
            if front.seq > seq {
                break;
            }
            let r = self.records.pop_front().expect("front checked");
            if r.seq == seq {
                predicted = r.state;
                on_record = true;
            }
        }

        let pos_err = (predicted.pos - server.pos).length();
        let yaw_err = angle_diff(predicted.yaw, server.yaw).abs();
        if pos_err <= POS_EPSILON && yaw_err <= YAW_EPSILON {
            return Some(AckCheck {
                on_record,
                error: pos_err,
                jump: None,
            });
        }

        // Mispredict: reset to the server state, replay unacked inputs, and
        // move the visual discontinuity into the decaying error offset.
        let old_visual = self.lerped_pose(&state).0 + self.error_offset;
        let mut new_state = server;
        let mut records = std::mem::take(&mut self.records);
        for rec in &mut records {
            new_state = self.step(&new_state, &rec.intent);
            rec.state = new_state;
        }
        self.records = records;
        self.error_offset = old_visual - new_state.pos;
        self.state = Some(new_state);
        self.prev_state = None;
        Some(AckCheck {
            on_record,
            error: pos_err,
            jump: Some((new_state.pos - state.pos).length()),
        })
    }

    /// Fixed-step prediction: consume accumulated time, one input sample per
    /// step pushed to `out` (seq owned here; epoch stamped by the backend).
    /// Idle freeze: while grounded with no input and no stop sample owed,
    /// no steps run and the seq space stands still — both sides are at a
    /// stable rest state, so there is nothing to predict.
    pub fn update(
        &mut self,
        dt: f32,
        move_dir: [f32; 2],
        yaw: f32,
        sprint: bool,
        jump_pressed: bool,
        out: &mut Vec<ClientInput>,
    ) {
        if !self.alive {
            return;
        }
        if jump_pressed {
            self.pending_jump = true;
        }
        let (Some(mut state), Some(epoch)) = (self.state, self.epoch) else {
            return;
        };

        let moving = move_dir != [0.0, 0.0];
        if moving {
            self.stop_pending = true;
        }
        if !(moving || self.pending_jump || !state.grounded || self.stop_pending) {
            // At rest both sides agree; render the rest pose exactly.
            self.accumulator = 0.0;
            self.prev_state = None;
            self.decay_error(dt);
            return;
        }

        self.accumulator += dt;
        let mut steps = 0;
        while self.accumulator >= MOVE_DT && steps < MAX_CATCHUP_STEPS {
            self.accumulator -= MOVE_DT;
            steps += 1;
            self.prev_state = Some(state);
            let intent = MoveIntent {
                move_dir,
                yaw,
                sprint,
                jump: std::mem::take(&mut self.pending_jump),
            };
            state = self.step(&state, &intent);
            if !moving && state.grounded {
                self.stop_pending = false;
            }
            let seq = self.next_seq;
            self.next_seq += 1;
            self.records.push_back(Record { seq, intent, state });
            if self.records.len() > MAX_UNANSWERED {
                self.records.pop_front();
            }
            out.push(ClientInput {
                epoch,
                seq,
                move_dir: intent.move_dir,
                yaw: intent.yaw,
                sprint: intent.sprint,
                jump: intent.jump,
            });
        }
        if self.accumulator >= MOVE_DT {
            // Catch-up cap hit: drop the excess instead of spiraling.
            self.accumulator %= MOVE_DT;
        }
        self.state = Some(state);
        self.decay_error(dt);
    }

    fn decay_error(&mut self, dt: f32) {
        self.error_offset *= (1.0 - dt / ERROR_DECAY_SECS).max(0.0);
        if self.error_offset.length_squared() < 1e-8 {
            self.error_offset = Vec3::ZERO;
        }
    }
}

fn angle_diff(a: f32, b: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a - b + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::border::{Place, CLOSED_AT_M, HANDOFF_AT_M};
    use game_shared::net::schema::PLAYER_SPEED_MPS;
    use glam::IVec2;

    fn greybox() -> Arc<ChunkStore> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../content/collision/greybox");
        Arc::new(ChunkStore::from_dir(std::path::Path::new(dir)).unwrap())
    }

    /// Runs `steps` inputs and returns the state after each.
    fn walk(prediction: &mut Prediction, steps: usize) -> Vec<MotionState> {
        let mut inputs = Vec::new();
        (0..steps)
            .map(|_| {
                prediction.update(MOVE_DT, [1.0, 0.0], 0.0, false, false, &mut inputs);
                prediction.state.unwrap()
            })
            .collect()
    }

    fn ack(p: &mut Prediction, seq: u32, s: &MotionState, off: f32) -> Option<AckCheck> {
        let pos = [s.pos.x + off, s.pos.y, s.pos.z];
        p.on_ack(1, seq, pos, s.vel.to_array(), s.yaw, s.grounded, true)
    }

    #[test]
    fn an_ack_is_compared_with_the_input_it_answers() {
        let mut prediction = Prediction::new(greybox());
        let start = MotionState {
            pos: Vec3::new(10.0, 10.0, 30.0),
            vel: Vec3::ZERO,
            yaw: 0.0,
            grounded: false,
            ground_ref: None,
        };
        assert_eq!(ack(&mut prediction, 0, &start, 0.0), None, "a new epoch");
        let states = walk(&mut prediction, 4);
        let right = AckCheck {
            on_record: true,
            error: 0.0,
            jump: None,
        };
        assert_eq!(ack(&mut prediction, 1, &states[0], 0.0), Some(right));

        // Half a metre off at input 2: the two inputs after it run again.
        let found = ack(&mut prediction, 2, &states[1], 0.5).unwrap();
        assert!(found.on_record);
        assert!((found.jump.unwrap() - 0.5).abs() < 0.01, "{found:?}");
        assert!((found.error - 0.5).abs() < 0.01, "{found:?}");

        // The answer to input 2 once more, of which nothing is known by now.
        let again = ack(&mut prediction, 2, &states[1], 0.5).unwrap();
        assert!(!again.on_record);
    }

    /// An input came late, and the server made that step without one.
    #[test]
    fn a_late_input_is_off_by_one_step_however_far_the_server_is() {
        for under_way in [2, 10] {
            let mut prediction = Prediction::new(greybox());
            let start = MotionState {
                pos: Vec3::new(10.0, 10.0, 30.0),
                vel: Vec3::ZERO,
                yaw: 0.0,
                grounded: false,
                ground_ref: None,
            };
            ack(&mut prediction, 0, &start, 0.0);
            let states = walk(&mut prediction, 60);
            ack(&mut prediction, 60, &states[59], 0.0);
            let states = walk(&mut prediction, under_way);
            let check = ack(&mut prediction, 60, &states[0], 0.0).unwrap();
            let step = PLAYER_SPEED_MPS * MOVE_DT;
            assert!(!check.on_record);
            assert!(
                (check.error - step * (under_way - 1) as f32).abs() < 0.01,
                "{check:?}"
            );
            assert!((check.off() - step).abs() < 0.01, "{check:?}");
        }
    }

    /// Of zone 0, with zone 1 beyond x = 0.
    fn walls(open: &[u32]) -> Walls {
        let column = |x| (0..2).map(move |y| IVec2::new(x, y)).collect();
        let place = Place::new(0, [(0, column(0)), (1, column(-1))]).expect("a border");
        Walls::new(Arc::new(place), open.to_vec())
    }

    fn intent(move_dir: [f32; 2]) -> MoveIntent {
        MoveIntent {
            move_dir,
            yaw: 0.0,
            sprint: false,
            jump: false,
        }
    }

    /// A server that answers each input with `its` walls, and `late` inputs later: how far
    /// the prediction was off at most, and where the player is in the end.
    fn against(
        walls_of: impl Fn(usize) -> (Walls, Walls),
        steps: usize,
        late: usize,
    ) -> (f32, f32) {
        let mut prediction = Prediction::new(greybox());
        let mut server = MotionState {
            pos: Vec3::new(2.0, 40.0, 30.0),
            vel: Vec3::ZERO,
            yaw: 0.0,
            grounded: false,
            ground_ref: None,
        };
        for _ in 0..100 {
            let stand = intent([0.0; 2]);
            server = motion::step(&MotionConfig::default(), &server, &stand, &greybox());
        }
        assert!(server.grounded);
        prediction.on_ack(1, 0, server.pos.to_array(), [0.0; 3], 0.0, true, true);
        let (mut inputs, mut answers, mut worst) = (Vec::new(), VecDeque::new(), 0f32);
        let store = greybox();
        for step in 0..steps {
            let (client, its) = walls_of(step);
            prediction.set_walls(Some(&client));
            prediction.update(MOVE_DT, [-1.0, 0.0], 0.0, false, false, &mut inputs);
            for input in inputs.drain(..) {
                let intent = intent(input.move_dir);
                let hold = |from, to| its.hold(from, to);
                let cfg = MotionConfig::default();
                server = motion::step_within(&cfg, &server, &intent, &store, hold);
                answers.push_back((input.seq, server));
            }
            if answers.len() > late {
                let (seq, state) = answers.pop_front().expect("just counted");
                let check = ack(&mut prediction, seq, &state, 0.0).expect("no new epoch");
                worst = worst.max(check.error).max(check.jump.unwrap_or(0.0));
            }
        }
        (worst, prediction.state.expect("seeded").pos.x)
    }

    #[test]
    fn a_closed_border_stops_the_prediction_where_it_stops_the_server() {
        let (off, x) = against(|_| (walls(&[]), walls(&[])), 200, 9);
        assert!(
            off <= POS_EPSILON && (x + CLOSED_AT_M).abs() < 0.01,
            "{off} at {x}"
        );
    }

    #[test]
    fn an_open_border_lets_the_prediction_through() {
        let (off, x) = against(|_| (walls(&[1]), walls(&[1])), 40, 9);
        assert!(off <= POS_EPSILON && x < -5.0, "{off} at {x}");
    }

    /// The client hears of it three steps later, and of what became of an input nine later.
    /// When it opens, that is all. When it closes behind somebody, the prediction walks on to
    /// the end of the strip between the two walls, as the server lets those who are in it.
    #[test]
    fn a_border_that_changes_costs_a_metre_at_most() {
        for (opens, change, most) in [
            (true, 100, PLAYER_SPEED_MPS * MOVE_DT * 3.0),
            (false, 24, HANDOFF_AT_M - CLOSED_AT_M),
        ] {
            let at = |step| walls(if (step >= change) == opens { &[1] } else { &[] });
            let (off, x) = against(|step| (at(step.saturating_sub(3)), at(step)), 130, 9);
            assert!(off <= most + 0.01, "{off} at {x}, {opens}");
            match opens {
                true => assert!(x < -HANDOFF_AT_M, "{x}"),
                false => assert!((x + CLOSED_AT_M).abs() < 0.01, "{x}"),
            }
        }
    }
}

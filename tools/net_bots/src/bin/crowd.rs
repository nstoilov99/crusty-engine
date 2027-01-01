//! Players for `cargo xtask handoff-check`, who cross the border of the first two zones of
//! the greybox again and again, or all in the same moment. It gets one word in each line
//! of stdin, and answers in lines. When stdin closes, everybody leaves.
//!
//! - At the start each one logs in where everybody does. `in <JSON>` has a [`Came`] for each:
//!   where the server had them. Then they gather side by side in the zone `--from`, and
//!   the answer is `gathered`.
//! - `walk`: they walk to the other zone in step. `at the wall` is when the closed border
//!   holds them all, `over` when all are 5 m into the other zone.
//! - `hop`: each one goes back and forth, as soon as they are on the other side.
//! - `lost` is somebody's connection to one of the zones that ended. If they played there,
//!   they log in again.

use std::io::BufRead;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use game_client_net::SpacetimeNetClient;
use game_shared::border::CLOSED_AT_M;
use game_shared::collision::cooked::CookedWorld;
use game_shared::net::protocol::{ClientInput, ModuleAddr};
use game_shared::net::schema::WORLD_COLLISION;
use game_shared::net::traits::{NeighbourEvent, NetClient, NetEvent};
use serde::Serialize;

const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
const PER_THREAD: usize = 5;
const STEP: Duration = Duration::from_millis(50);
/// From the border, where it is flat.
const START: f32 = 8.0;
const DEEP: f32 = 5.0;

const GATHER: u8 = 0;
const WALK: u8 = 1;
const HOP: u8 = 2;
const LEAVE: u8 = 3;

/// Where the server had a player when they logged in.
#[derive(Clone, Serialize)]
struct Came {
    player: String,
    zone: u32,
    pos: [f32; 3],
}

/// What the others wait for.
#[derive(Clone, Default)]
struct State {
    came: Option<Came>,
    gathered: bool,
    at_the_wall: bool,
    over: bool,
}

struct Walker {
    client: SpacetimeNetClient,
    addr: ModuleAddr,
    from: u32,
    y: f32,
    zone: Option<u32>,
    pos: [f32; 3],
    grounded: bool,
    /// Of the last answer, and of the last input.
    ack: (u32, u32),
    sent: (u32, u32),
    next_step: Instant,
    /// Where it was told to go.
    goal: Option<u32>,
    log_in_at: Option<Instant>,
    state: State,
}

/// Zone 0 lies at x > 0 and zone 1 at x < 0.
fn side(zone: u32) -> f32 {
    [1.0, -1.0][zone as usize % 2]
}

impl Walker {
    fn new(number: u64, addr: &ModuleAddr, from: u32, hash: u64) -> Self {
        let mut client = SpacetimeNetClient::new().without_world_events();
        client.set_world(addr.module.clone());
        client.set_net_id(format!("walker-{number}"));
        client.set_expected_collision_hash(hash);
        client.connect(addr);
        Self {
            client,
            addr: addr.clone(),
            from,
            y: 170.0 + number as f32 * 0.5,
            zone: None,
            pos: [0.0; 3],
            grounded: false,
            ack: (0, 0),
            sent: (0, 0),
            next_step: Instant::now(),
            goal: None,
            log_in_at: None,
            state: State::default(),
        }
    }

    fn step(&mut self, phase: u8) {
        let mut events = Vec::new();
        self.client.poll(&mut events);
        for event in events {
            match event {
                NetEvent::OwnStateAck {
                    epoch,
                    seq,
                    pos,
                    grounded,
                    ..
                } => {
                    (self.ack, self.pos, self.grounded) = ((epoch, seq), pos, grounded);
                    self.zone = self.client.zone_id();
                    if let (None, Some(zone)) = (&self.state.came, self.zone) {
                        self.state.came =
                            self.client
                                .identity_hex()
                                .map(|player| Came { player, zone, pos });
                    }
                }
                NetEvent::Disconnected(why) => {
                    eprintln!("{why:?}");
                    println!("lost");
                    (self.zone, self.goal) = (None, None);
                    self.log_in_at = Some(Instant::now() + Duration::from_millis(200));
                }
                NetEvent::Neighbour {
                    what: NeighbourEvent::Lost(why),
                    ..
                } => {
                    eprintln!("{why}");
                    println!("lost");
                }
                _ => {}
            }
        }
        if self.log_in_at.is_some_and(|at| at <= Instant::now()) {
            self.log_in_at = None;
            self.client.connect(&self.addr);
        }
        let Some(zone) = self.zone else {
            return;
        };
        let to = 1 - self.from;
        // How far on their way over the border.
        let on = self.pos[0] * side(to);
        match phase {
            GATHER => {
                self.go(self.from);
                let there = (on + START).abs() < 0.5 && (self.pos[1] - self.y).abs() < 0.5;
                self.state.gathered = there && self.grounded && zone == self.from;
            }
            WALK => {
                self.state.at_the_wall = (on - CLOSED_AT_M).abs() < 0.02 && zone == self.from;
                self.state.over = on > DEEP && zone == to;
                if !self.state.over {
                    self.walk(side(to));
                }
            }
            HOP => self.go(1 - zone),
            _ => {}
        }
    }

    fn go(&mut self, zone: u32) {
        if self.goal != Some(zone) {
            self.goal = Some(zone);
            // Dropped from above the ground.
            let z = if self.grounded {
                self.pos[2] + 1.0
            } else {
                30.0
            };
            self.client.dev_go([START * side(zone), self.y, z]);
        }
    }

    fn walk(&mut self, direction: f32) {
        let now = Instant::now();
        if now < self.next_step {
            return;
        }
        self.next_step = (self.next_step + STEP).max(now);
        let (epoch, seq) = self.ack;
        let seq = match self.sent {
            (of, sent) if of == epoch => sent.max(seq) + 1,
            _ => seq + 1,
        };
        self.sent = (epoch, seq);
        self.client.send_input(&ClientInput {
            epoch,
            seq,
            move_dir: [direction, 0.0],
            yaw: 0.0,
            sprint: false,
            jump: false,
        });
    }
}

fn main() -> Result<(), String> {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        print(panic);
        std::process::exit(101);
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [host, module, count, from] = args.as_slice() else {
        return Err("usage: crowd <host> <module> <players> <from zone>".into());
    };
    let number = |text: &String| text.parse::<u32>().map_err(|e| format!("'{text}': {e}"));
    let (count, from) = (number(count)? as usize, number(from)?);
    let addr = ModuleAddr {
        host: host.clone(),
        module: module.clone(),
    };
    let hash = CookedWorld::read(&Path::new(CONTENT).join(WORLD_COLLISION))?.hash;

    let phase = Arc::new(AtomicU8::new(GATHER));
    let told = phase.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.as_str() {
                "walk" => told.store(WALK, Ordering::Relaxed),
                "hop" => told.store(HOP, Ordering::Relaxed),
                other => eprintln!("'{other}' is no word for a crowd"),
            }
        }
        told.store(LEAVE, Ordering::Relaxed);
    });

    let states = Mutex::new(vec![State::default(); count]);
    std::thread::scope(|scope| {
        for first in (0..count).step_by(PER_THREAD) {
            let (addr, states, phase) = (&addr, &states, &phase);
            scope.spawn(move || {
                let numbers = first..count.min(first + PER_THREAD);
                let new = |n| Walker::new(n as u64, addr, from, hash);
                let mut walkers: Vec<Walker> = numbers.clone().map(new).collect();
                loop {
                    let now = phase.load(Ordering::Relaxed);
                    if now == LEAVE {
                        break;
                    }
                    walkers.iter_mut().for_each(|walker| walker.step(now));
                    let mut states = states.lock().expect("a panic ends the process");
                    for (state, walker) in states[numbers.clone()].iter_mut().zip(&walkers) {
                        state.clone_from(&walker.state);
                    }
                    drop(states);
                    std::thread::sleep(Duration::from_millis(2));
                }
                for walker in &mut walkers {
                    walker.client.disconnect();
                }
            });
        }
        let mut told = [false; 4];
        while phase.load(Ordering::Relaxed) != LEAVE {
            let states = states.lock().expect("a panic ends the process").clone();
            let came: Option<Vec<&Came>> = states.iter().map(|s| s.came.as_ref()).collect();
            let all = |is: fn(&State) -> bool| states.iter().all(is);
            let lines = [
                came.map(|came| format!("in {}", serde_json::json!(came))),
                all(|s| s.gathered).then(|| "gathered".to_string()),
                all(|s| s.at_the_wall).then(|| "at the wall".to_string()),
                all(|s| s.over).then(|| "over".to_string()),
            ];
            for (line, told) in lines.into_iter().zip(&mut told) {
                if let Some(line) = line.filter(|_| !*told) {
                    *told = true;
                    println!("{line}");
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    Ok(())
}

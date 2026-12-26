//! Animation parameters of the characters a net session replicates (ADR
//! 0002). What they share with offline play is in `anim_bridge`.

use std::collections::HashMap;

use rust_engine::engine::animation::graph::AnimGraphRuntime;
use rust_engine::engine::ecs::components::Transform;
use rust_engine::engine::ecs::hierarchy::Parent;

use crate::anim_bridge::{apply, AliveEdge, CharacterRig, LocalDeriver, ParamWrites};
use crate::replication::{NetLocalPlayer, Replication};
use game_client_net::prediction::Prediction;
use game_shared::components::NetProxy;

/// Smoothing time constant for the remote speed estimate — long enough to
/// damp interpolation jitter, short enough that walk→run reads promptly.
const SPEED_SMOOTH_TAU: f32 = 0.1;
/// Nothing legitimate moves faster; caps spikes from irregular frame times.
const MAX_SPEED: f32 = 8.0;
/// A one-frame jump beyond this is a warp (spawn snap, big reconcile), not
/// motion: hold pose instead of flashing a sprint.
const TELEPORT_DIST: f32 = 2.0;
/// |vertical velocity| above this reads as airborne. Between jump-arc speeds
/// (`jump_height` 1.6 m ≈ 5.6 m/s take-off at g = 9.81) and flat/gentle-
/// slope walking; steep-ramp sprints may briefly misread — the ADR 0002
/// approximation trade, accepted.
const AIRBORNE_VZ: f32 = 2.0;

/// Remote proxy: parameters derived from the interpolated transform the
/// replication layer already writes (velocity is not kept client-side, so
/// position deltas are the honest source) plus the latest combat row.
#[derive(Default)]
pub struct RemoteDeriver {
    last_pos: Option<[f32; 3]>,
    speed: f32,
    grounded: Option<bool>,
    edge: AliveEdge,
}

impl RemoteDeriver {
    pub fn step(&mut self, pos: [f32; 3], alive: bool, dt: f32) -> ParamWrites {
        let fire_died = self.edge.step(alive);
        if dt > 1e-4 {
            if let Some(last) = self.last_pos {
                let (dx, dy, dz) = (pos[0] - last[0], pos[1] - last[1], pos[2] - last[2]);
                let horizontal = (dx * dx + dy * dy).sqrt();
                if horizontal > TELEPORT_DIST {
                    self.speed = 0.0;
                    self.grounded = Some(true);
                } else {
                    let raw = (horizontal / dt).min(MAX_SPEED);
                    let alpha = (dt / SPEED_SMOOTH_TAU).min(1.0);
                    self.speed += (raw - self.speed) * alpha;
                    self.grounded = Some((dz / dt).abs() < AIRBORNE_VZ);
                }
            }
            self.last_pos = Some(pos);
        }
        ParamWrites {
            speed: self.speed,
            grounded: self.grounded.unwrap_or(true),
            alive,
            fire_died,
        }
    }
}

/// Where a rig's parameters come from — resolved per frame in a read-only
/// pass so the write pass can borrow runtimes mutably.
enum Source {
    Local,
    Remote { pos: [f32; 3], alive: bool },
}

/// Per-frame parameter derivation for every [`CharacterRig`] in the world.
/// Owned by the net session; ticks right after proxy interpolation so remote
/// deltas measure this frame's rendered motion.
#[derive(Default)]
pub struct AnimBridge {
    local: LocalDeriver,
    remote: HashMap<hecs::Entity, RemoteDeriver>,
}

impl AnimBridge {
    pub fn update(
        &mut self,
        world: &mut hecs::World,
        dt: f32,
        prediction: &Prediction,
        replication: &Replication,
    ) {
        // Read pass: plain data out, no long-lived borrows.
        let mut rigs: Vec<(hecs::Entity, Source)> = Vec::new();
        for (child, (_rig, parent)) in world.query::<(&CharacterRig, &Parent)>().iter() {
            let owner = parent.0;
            if world.get::<&NetLocalPlayer>(owner).is_ok() {
                rigs.push((child, Source::Local));
            } else if let Ok(proxy) = world.get::<&NetProxy>(owner) {
                let Ok(t) = world.get::<&Transform>(owner) else {
                    continue;
                };
                // Coarse (far-tier) proxies carry no combat row: alive.
                let alive = replication
                    .combat_state(proxy.entity_id, proxy.generation)
                    .is_none_or(|c| c.alive);
                rigs.push((
                    child,
                    Source::Remote {
                        pos: [t.position.x, t.position.y, t.position.z],
                        alive,
                    },
                ));
            }
        }

        // Write pass. A rig whose machine has not armed yet has no runtime:
        // the deriver must not step either, so one-shot edges (a proxy that
        // spawns already dead) still fire on the first frame that can hear
        // them, not into the void.
        for (child, source) in rigs {
            let Ok(mut rt) = world.get::<&mut AnimGraphRuntime>(child) else {
                continue;
            };
            let writes = match source {
                Source::Local => match prediction.anim_motion() {
                    Some((vel, grounded)) => self.local.step(vel, grounded, prediction.alive()),
                    None => continue, // not in world yet
                },
                Source::Remote { pos, alive } => {
                    self.remote.entry(child).or_default().step(pos, alive, dt)
                }
            };
            apply(&writes, &mut rt.params);
        }
        self.remote.retain(|e, _| world.contains(*e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_speed_converges_on_steady_motion() {
        let mut d = RemoteDeriver::default();
        let dt = 1.0 / 60.0;
        // 4 m/s along +X on flat ground.
        let mut w = d.step([0.0, 0.0, 1.0], true, dt);
        assert_eq!(w.speed, 0.0, "first sample has no delta yet");
        for i in 1..=60 {
            w = d.step([4.0 * dt * i as f32, 0.0, 1.0], true, dt);
        }
        assert!(
            (w.speed - 4.0).abs() < 0.2,
            "smoothed speed ≈ 4, got {}",
            w.speed
        );
        assert!(w.grounded);
    }

    #[test]
    fn remote_vertical_motion_reads_airborne() {
        let mut d = RemoteDeriver::default();
        let dt = 1.0 / 60.0;
        d.step([0.0, 0.0, 0.0], true, dt);
        let w = d.step([0.0, 0.0, 6.0 * dt], true, dt); // rising 6 m/s
        assert!(!w.grounded, "jump arc reads airborne");
        let w = d.step([0.0, 0.0, 6.0 * dt + 0.001], true, dt); // apex-ish
        assert!(w.grounded, "near-zero vertical speed reads grounded");
    }

    #[test]
    fn remote_teleport_holds_pose_instead_of_sprinting() {
        let mut d = RemoteDeriver::default();
        let dt = 1.0 / 60.0;
        d.step([0.0, 0.0, 0.0], true, dt);
        for i in 1..=30 {
            d.step([6.0 * dt * i as f32, 0.0, 0.0], true, dt);
        }
        let w = d.step([500.0, 0.0, 0.0], true, dt); // spawn snap / warp
        assert_eq!(w.speed, 0.0, "warp resets speed");
        assert!(w.grounded);
    }

    #[test]
    fn remote_zero_dt_changes_nothing() {
        let mut d = RemoteDeriver::default();
        let dt = 1.0 / 60.0;
        d.step([0.0; 3], true, dt);
        let before = d.step([1.0 * dt, 0.0, 0.0], true, dt);
        let w = d.step([99.0, 99.0, 99.0], true, 0.0);
        assert_eq!(w.speed, before.speed, "no time, no new estimate");
        assert!(w.speed.is_finite());
    }

    #[test]
    fn remote_death_edge_fires_died() {
        let mut d = RemoteDeriver::default();
        let dt = 1.0 / 60.0;
        assert!(!d.step([0.0; 3], true, dt).fire_died);
        assert!(d.step([0.0; 3], false, dt).fire_died);
        assert!(!d.step([0.0; 3], false, dt).fire_died);
    }
}

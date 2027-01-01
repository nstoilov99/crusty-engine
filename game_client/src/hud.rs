//! Standalone in-game HUD, drawn with crusty-gui (M7 D7): connection chip,
//! unit frames, action bar with cooldown sweeps, cast bar, respawn overlay.

use crate::net::{HudState, HudTarget};
use game_client_net::OwnCombat;
use game_shared::combat::{self, Abilities, AbilityId, SLOTS};
use rust_engine::engine::gui::crusty::{Color, Elide, Painter, Pos2, Rect, Ui, Vec2};

const MARGIN: f32 = 10.0;
const FONT_PX: f32 = 13.0;
const SMALL_PX: f32 = 11.0;
const NOTICE_PX: f32 = 16.0;
const NOTICE_W: f32 = 600.0;
const SLOT: f32 = 48.0;
const GAP: f32 = 6.0;
const FRAME_W: f32 = 190.0;
const FRAME_H: f32 = 66.0;
const BAR_H: f32 = 14.0;

const PANEL_BG: Color = Color::rgba(0.0, 0.0, 0.0, 0.55);
const BAR_BG: Color = Color::rgba(0.12, 0.12, 0.14, 0.85);
const HP_COL: Color = Color::rgb(0.30, 0.72, 0.30);
const MANA_COL: Color = Color::rgb(0.25, 0.45, 0.90);
const CAST_COL: Color = Color::rgb(0.85, 0.62, 0.20);
const DIM_TEXT: Color = Color::rgba(1.0, 1.0, 1.0, 0.65);

pub fn draw(ui: &mut Ui, state: Option<&HudState>) {
    let Some(s) = state else { return };
    let screen = ui.available();
    let mut p = ui.painter();
    chip(&mut p, screen, &s.status);
    if let Some(own) = &s.own {
        own_frame(&mut p, own);
        let abilities = s.abilities.as_deref();
        action_bar(&mut p, screen, own, abilities, s.server_now_us);
        cast_bar(&mut p, screen, own, abilities, s.server_now_us);
        if !own.alive {
            respawn_overlay(&mut p, screen, own, s.server_now_us);
        }
    }
    if let Some(t) = &s.target {
        target_frame(&mut p, t, s.abilities.as_deref());
    }
    if let Some(text) = &s.notice {
        notice(&mut p, screen, text);
    }
}

fn secs_until(now_us: u64, at_us: u64) -> f32 {
    at_us.saturating_sub(now_us) as f32 / 1_000_000.0
}

/// Top-right chip with the net status line.
fn chip(p: &mut Painter, screen: Rect, status: &str) {
    let pad = Vec2::new(8.0, 4.0);
    let text_size = p.measure_text(status, FONT_PX, None);
    let size = text_size + pad * 2.0;
    let min = Pos2::new(screen.max.x - MARGIN - size.x, screen.min.y + MARGIN);
    p.rect_filled(Rect::from_min_size(min, size), 4.0, PANEL_BG);
    p.text(min + pad, status, FONT_PX, Color::WHITE, None);
}

/// Translucent overlay on top of other widgets. Rrect fills take the glass
/// shader path, which writes opaque against the standalone's null backdrop
/// and would erase everything beneath — so overlays are plain alpha-blended
/// geometry, corners beveled to hug the slot rounding.
fn overlay(p: &mut Painter, rect: Rect, cut: f32, color: Color) {
    let (l, t, r, b) = (rect.min.x, rect.min.y, rect.max.x, rect.max.y);
    p.convex_polygon_filled(
        vec![
            Pos2::new(l + cut, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, t + cut),
            Pos2::new(r, b - cut),
            Pos2::new(r - cut, b),
            Pos2::new(l + cut, b),
            Pos2::new(l, b - cut),
            Pos2::new(l, t + cut),
        ],
        color,
    );
}

/// Filled fraction bar with a centered label.
fn bar(p: &mut Painter, rect: Rect, frac: f32, fill: Color, label: &str) {
    p.rect_filled(rect, 2.0, BAR_BG);
    let w = rect.width() * frac.clamp(0.0, 1.0);
    if w > 0.5 {
        p.rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(w, rect.height())),
            2.0,
            fill,
        );
    }
    // The time that is left of a cast is at the right end.
    let label = p.elide(label, SMALL_PX, rect.width() - 80.0, Elide::End);
    let size = p.measure_text(&label, SMALL_PX, None);
    p.text(
        rect.center() - size * 0.5,
        &label,
        SMALL_PX,
        Color::WHITE,
        None,
    );
}

fn unit_frame(p: &mut Painter, min: Pos2, name: &str, name_col: Color) -> Rect {
    let panel = Rect::from_min_size(min, Vec2::new(FRAME_W, FRAME_H));
    p.rect_filled(panel, 4.0, PANEL_BG);
    p.text(
        Pos2::new(min.x + 8.0, min.y + 5.0),
        name,
        FONT_PX,
        name_col,
        None,
    );
    panel
}

fn frame_bar_rect(panel: Rect, row: usize) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            panel.min.x + 8.0,
            panel.min.y + 24.0 + row as f32 * (BAR_H + 6.0),
        ),
        Vec2::new(FRAME_W - 16.0, BAR_H),
    )
}

/// Top-left: local player hp + mana.
fn own_frame(p: &mut Painter, own: &OwnCombat) {
    let panel = unit_frame(p, Pos2::new(MARGIN, MARGIN), "You", Color::WHITE);
    bar(
        p,
        frame_bar_rect(panel, 0),
        own.hp / own.hp_max.max(1.0),
        HP_COL,
        &format!("{:.0} / {:.0}", own.hp, own.hp_max),
    );
    bar(
        p,
        frame_bar_rect(panel, 1),
        own.mana / own.mana_max.max(1.0),
        MANA_COL,
        &format!("{:.0} / {:.0}", own.mana, own.mana_max),
    );
}

/// Beside the own frame: target hp, plus the target's cast if any.
fn target_frame(p: &mut Painter, t: &HudTarget, abilities: Option<&Abilities>) {
    let min = Pos2::new(MARGIN + FRAME_W + MARGIN, MARGIN);
    let name_col = if t.alive {
        Color::WHITE
    } else {
        Color::rgba(1.0, 0.45, 0.45, 1.0)
    };
    let panel = unit_frame(p, min, &t.label, name_col);
    let label = if t.alive {
        format!("{:.0} / {:.0}", t.hp, t.hp_max)
    } else {
        "Dead".to_string()
    };
    bar(
        p,
        frame_bar_rect(panel, 0),
        t.hp / t.hp_max.max(1.0),
        HP_COL,
        &label,
    );
    if let Some(cast) = &t.cast {
        let dur = cast.finish_us.saturating_sub(cast.start_us);
        if dur > 0 {
            let frac = t.now_us.saturating_sub(cast.start_us) as f32 / dur as f32;
            bar(
                p,
                frame_bar_rect(panel, 1),
                frac,
                CAST_COL,
                ability_name(abilities, cast.ability_id),
            );
        }
    }
}

/// The part of an ability's cooldown that is left, 0 to 1, and its seconds. By the start and
/// end that the server gave it, since the ability may have got another cooldown meanwhile.
fn cooldown_left(own: &OwnCombat, ability_id: u16, now_us: u64) -> Option<(f32, f32)> {
    let mut running = own.cooldowns.iter();
    let cooldown = running.find(|it| it.ability_id == ability_id && it.ready_us > now_us)?;
    let whole = cooldown.ready_us.saturating_sub(cooldown.start_us) as f32 / 1_000_000.0;
    let left = secs_until(now_us, cooldown.ready_us);
    Some(((left / whole).min(1.0), left))
}

/// Bottom-center: one slot per number key with cooldown
/// sweep, GCD dimming and a blue tint when mana is short. One without an ability is empty.
fn action_bar(
    p: &mut Painter,
    screen: Rect,
    own: &OwnCombat,
    abilities: Option<&Abilities>,
    now_us: u64,
) {
    let n = f32::from(SLOTS);
    let x0 = screen.center().x - (n * SLOT + (n - 1.0) * GAP) * 0.5;
    let y = screen.max.y - MARGIN - SLOT;
    for slot in 1..=SLOTS {
        let rect = Rect::from_min_size(
            Pos2::new(x0 + f32::from(slot - 1) * (SLOT + GAP), y),
            Vec2::new(SLOT, SLOT),
        );
        p.rect_filled(rect, 4.0, Color::rgba(0.08, 0.08, 0.10, 0.85));
        let ability = abilities.and_then(|all| all.in_slot(slot));
        if ability.is_some_and(|(_, row)| own.mana < row.mana_cost) {
            overlay(p, rect, 4.0, Color::rgba(0.20, 0.30, 0.70, 0.35));
        }
        p.text(
            Pos2::new(rect.min.x + 4.0, rect.min.y + 3.0),
            &slot.to_string(),
            SMALL_PX,
            DIM_TEXT,
            None,
        );
        p.rect_stroke(rect, 4.0, 1.0, Color::rgba(1.0, 1.0, 1.0, 0.25));
        let Some((def, row)) = ability else {
            // Dim, or it would look ready beside slots that are not.
            overlay(p, rect, 4.0, Color::rgba(0.0, 0.0, 0.0, 0.40));
            continue;
        };
        let name = p.elide(&row.name, SMALL_PX, SLOT - 4.0, Elide::End);
        let name_size = p.measure_text(&name, SMALL_PX, None);
        p.text(
            Pos2::new(
                rect.center().x - name_size.x * 0.5,
                rect.max.y - name_size.y - 3.0,
            ),
            &name,
            SMALL_PX,
            Color::WHITE,
            None,
        );

        if let Some((part, remaining)) = cooldown_left(own, def.id.0, now_us) {
            overlay(p, rect, 4.0, Color::rgba(0.0, 0.0, 0.0, 0.40));
            cooldown_pie(p, rect, part);
            let txt = format!("{:.0}", remaining.ceil());
            let size = p.measure_text(&txt, 16.0, None);
            p.text(rect.center() - size * 0.5, &txt, 16.0, Color::WHITE, None);
        } else if now_us < own.gcd_until_us {
            overlay(p, rect, 4.0, Color::rgba(0.0, 0.0, 0.0, 0.40));
        }
    }
}

/// Pie overlay for the remaining cooldown fraction, ending at 12 o'clock so
/// the dark edge unwinds clockwise as time passes. Drawn as a raw mesh —
/// `convex_polygon_filled` can't represent a >half-circle pie.
fn cooldown_pie(p: &mut Painter, rect: Rect, frac: f32) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let center = rect.center();
    let r = rect.width() * 0.42;
    let col = Color::rgba(0.0, 0.0, 0.0, 0.85);
    let steps = ((frac * 32.0).ceil() as u32).max(1);
    let mut vertices = vec![(center, col)];
    for i in 0..=steps {
        let a = -FRAC_PI_2 - frac * TAU * (1.0 - i as f32 / steps as f32);
        vertices.push((
            Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r),
            col,
        ));
    }
    let indices = (1..=steps).flat_map(|i| [0, i, i + 1]).collect();
    p.mesh(vertices, indices);
}

/// Above the action bar (same width): own cast progress plus time left.
fn cast_bar(
    p: &mut Painter,
    screen: Rect,
    own: &OwnCombat,
    abilities: Option<&Abilities>,
    now_us: u64,
) {
    let Some(cast) = &own.active_cast else { return };
    let dur = cast.finish_us.saturating_sub(cast.start_us);
    if dur == 0 {
        return;
    }
    let frac = now_us.saturating_sub(cast.start_us) as f32 / dur as f32;
    let n = f32::from(SLOTS);
    let size = Vec2::new(n * SLOT + (n - 1.0) * GAP, 18.0);
    let min = Pos2::new(
        screen.center().x - size.x * 0.5,
        screen.max.y - MARGIN - SLOT - GAP - size.y,
    );
    let rect = Rect::from_min_size(min, size);
    bar(
        p,
        rect,
        frac,
        CAST_COL,
        ability_name(abilities, cast.ability_id),
    );
    let left = format!("{:.1}s", secs_until(now_us, cast.finish_us));
    let ts = p.measure_text(&left, SMALL_PX, None);
    p.text(
        Pos2::new(rect.max.x - ts.x - 6.0, rect.center().y - ts.y * 0.5),
        &left,
        SMALL_PX,
        Color::WHITE,
        None,
    );
}

/// Centered below the frames at the top, and above where one looks at while walking.
fn notice(p: &mut Painter, screen: Rect, text: &str) {
    let pad = Vec2::new(14.0, 8.0);
    let width = NOTICE_W.min(screen.width() - 2.0 * (MARGIN + pad.x));
    let size = p.measure_text(text, NOTICE_PX, Some(width));
    let center = Pos2::new(screen.center().x, screen.min.y + screen.height() * 0.2);
    let panel = Rect::from_center_size(center, size + pad * 2.0);
    p.rect_filled(panel, 4.0, PANEL_BG);
    p.text(panel.min + pad, text, NOTICE_PX, Color::WHITE, Some(width));
}

/// Centered notice with the respawn countdown while dead.
fn respawn_overlay(p: &mut Painter, screen: Rect, own: &OwnCombat, now_us: u64) {
    let txt = format!(
        "Respawn in {:.0}s",
        secs_until(now_us, own.respawn_at_us).ceil()
    );
    let size = p.measure_text(&txt, 18.0, None);
    let pad = Vec2::new(14.0, 8.0);
    let center = Pos2::new(screen.center().x, screen.min.y + screen.height() * 0.38);
    let panel = Rect::from_center_size(center, size + pad * 2.0);
    p.rect_filled(panel, 4.0, PANEL_BG);
    p.text(
        panel.min + pad,
        &txt,
        18.0,
        Color::rgba(1.0, 0.45, 0.45, 1.0),
        None,
    );
}

/// A cast goes on for the time it has when its ability is taken away.
fn ability_name(abilities: Option<&Abilities>, ability_id: u16) -> &str {
    let row = combat::ability(AbilityId(ability_id))
        .zip(abilities)
        .and_then(|(def, all)| all.rows.get(def.key));
    row.map_or("Cast", |row| &row.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_client_net::Cooldown;

    #[test]
    fn a_running_cooldown_has_its_own_length() {
        let nova = combat::NOVA.0;
        let own = OwnCombat {
            cooldowns: vec![Cooldown {
                ability_id: nova,
                start_us: 10_000_000,
                ready_us: 18_000_000,
            }],
            ..Default::default()
        };
        assert_eq!(cooldown_left(&own, nova, 10_000_000), Some((1.0, 8.0)));
        assert_eq!(cooldown_left(&own, nova, 16_000_000), Some((0.25, 2.0)));
        assert_eq!(cooldown_left(&own, nova, 18_000_000), None);
        assert_eq!(cooldown_left(&own, combat::HEAL.0, 16_000_000), None);
        // The clock of this computer may be a little behind.
        assert_eq!(cooldown_left(&own, nova, 9_000_000), Some((1.0, 9.0)));
    }
}

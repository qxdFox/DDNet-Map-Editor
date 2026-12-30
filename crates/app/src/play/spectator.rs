//! The menu to choose whom the free camera follows, and the crosshair of who is followed. This
//! follows DDNet's `spectator.cpp` and `CHud::RenderCursor`, without its multi view.

use super::bind_wheel::LETTERS;
use super::{Play, mix};
use crate::app::Editor;
use crate::canvas::Transform;
use crate::mouse_cursor::MouseCursor;
use crate::tee::{Pictures, Sheet};
use client::Client;
use eframe::egui::*;
use eframe::emath::GuiRounding;
use physics::{Eyes, Weapon};
use std::f32::consts::FRAC_1_SQRT_2;
use std::time::Instant;

/// The height of the window, and half of that of the menu
const HEIGHT: f32 = 1200.0;
const HALF: f32 = 300.0;
const MARGIN: f32 = 20.0;
/// Of the button for the free view, which is at the top
const BUTTON: f32 = 60.0;
const COLUMN: f32 = 290.0;
/// Where the first player is, from the middle
const TOP: f32 = -190.0;
const CURSOR: f32 = 48.0;
/// The length of the diagonal of a crosshair
const CROSSHAIR: f32 = 64.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Free,
    Tee(usize),
}

/// How big everything is, which depends on the number of players
#[derive(Clone, Copy)]
struct Layout {
    /// Half of the width
    half: f32,
    line: f32,
    /// How many are below each other
    rows: usize,
    font: f32,
    tee: f32,
    rounding: f32,
    /// Where the box of a player is, from their line
    shift: Vec2,
}

impl Layout {
    fn new(players: usize) -> Self {
        let (line, rows, font, tee, rounding, shift) = match players {
            ..=32 => (60.0, 8, 20.0, 1.0, 30.0, vec2(0.0, -10.0)),
            33..=64 => (30.0, 16, 18.0, 0.7, 10.0, vec2(6.0, 3.0)),
            65..=96 => (19.0, 24, 16.0, 0.45, 6.0, vec2(6.0, 3.0)),
            _ => (15.0, 32, 15.0, 0.3, 5.0, vec2(6.0, 3.0)),
        };
        Self {
            half: if players > 16 { 600.0 } else { 300.0 },
            line,
            rows,
            font,
            tee,
            rounding,
            shift,
        }
    }

    fn free_view(&self) -> Rect {
        let at = pos2(MARGIN - self.half, MARGIN - HALF);
        Rect::from_min_size(at, vec2(self.half * 2.0 / 3.0 - 40.0, BUTTON))
    }

    /// Where the line of a player starts
    fn place(&self, i: usize) -> Pos2 {
        let (column, row) = (i / self.rows, i % self.rows);
        let x = 35.0 - self.half + column as f32 * COLUMN;
        pos2(x, TOP + row as f32 * self.line)
    }

    fn player(&self, i: usize) -> Rect {
        let size = vec2(270.0 - self.shift.x, self.line);
        Rect::from_min_size(self.place(i) + vec2(-10.0, 0.0) + self.shift, size)
    }
}

#[derive(Default)]
pub struct Menu {
    pub is_open: bool,
    /// From the middle. It stays when the menu closes.
    pub mouse: Vec2,
}

impl Menu {
    /// Returns whether it was open.
    pub fn close(&mut self) -> bool {
        std::mem::take(&mut self.is_open)
    }

    pub fn move_by(&mut self, delta: Vec2, players: usize) {
        let limit = vec2(Layout::new(players).half, HALF) - Vec2::splat(MARGIN);
        self.mouse = (self.mouse + delta).clamp(-limit, limit);
    }

    pub fn choice(&self, players: &[usize]) -> Option<Choice> {
        let layout = Layout::new(players.len());
        let mouse = self.mouse.to_pos2();
        if layout.free_view().contains(mouse) {
            return Some(Choice::Free);
        }
        let chosen = (0..players.len()).find(|i| layout.player(*i).contains(mouse))?;
        Some(Choice::Tee(players[chosen]))
    }
}

/// The crosshair in game.png for a weapon
pub fn crosshair(weapon: Option<Weapon>) -> [u8; 4] {
    match weapon {
        Some(Weapon::Hammer) | None => [0, 0, 2, 2],
        Some(Weapon::Gun) => [0, 4, 2, 2],
        Some(Weapon::Shotgun) => [0, 6, 2, 2],
        Some(Weapon::Grenade) => [0, 8, 2, 2],
        Some(Weapon::Laser) => [0, 12, 2, 2],
        Some(Weapon::Ninja) => [0, 10, 2, 2],
    }
}

/// Keeps a place inside of the window, on the line to its middle. Returns whether it was outside.
fn keep_inside(at: Pos2, window: Rect) -> (Pos2, bool) {
    let from_middle = at - window.center();
    let parts = from_middle.abs() / (window.size() / 2.0);
    let factor = parts.max_elem().max(1.0);
    (window.center() + from_middle / factor, factor > 1.0)
}

impl Play {
    /// Everybody who has a tee, starting with the own ones
    pub(super) fn players(&self) -> Vec<usize> {
        let all = 0..self.game.world.cores.len();
        let mut players: Vec<usize> = all.filter(|id| self.position(*id).is_some()).collect();
        players.sort_by_key(|id| self.own(*id).unwrap_or(usize::MAX));
        players
    }

    pub(super) fn spectate(&mut self, choice: Choice) {
        let follows = match choice {
            Choice::Free => None,
            Choice::Tee(id) if self.position(id).is_some() => Some(id),
            Choice::Tee(_) => return,
        };
        if self.is_free && self.follows != follows {
            self.glide = Some((self.position, Instant::now()));
            self.follows = follows;
        }
    }

    pub(super) fn spectate_next(&mut self, back: bool) {
        let players = self.players();
        let current = players.iter().position(|id| Some(*id) == self.follows);
        let last = players.len().saturating_sub(1);
        let next = match (current, back) {
            (None | Some(0), true) => last,
            (Some(i), true) => i - 1,
            (Some(i), false) if i < last => i + 1,
            (_, false) => 0,
        };
        if let Some(id) = players.get(next) {
            self.spectate(Choice::Tee(*id));
        }
    }

    /// The one next to the camera, without the own tee and the one that is followed
    pub(super) fn spectate_closest(&mut self) {
        let distance = |id: &usize| Some((self.position(*id)? - self.position).length_sq());
        let mut others = self.players();
        others.retain(|id| self.own(*id) != Some(0) && Some(*id) != self.follows);
        let closest = others
            .into_iter()
            .filter_map(|id| Some((distance(&id)?, id)));
        if let Some((_, id)) = closest.min_by(|a, b| a.0.total_cmp(&b.0)) {
            self.spectate(Choice::Tee(id));
        }
    }

    /// Whether the mouse chooses something at the moment
    pub(super) fn is_choosing(&self) -> bool {
        self.wheel.is_open || self.bind_wheel.is_open || self.spectator.is_open
    }

    pub(super) fn draw_spectator_menu(
        &self,
        painter: &Painter,
        window: Rect,
        names: &[(usize, String)],
        cursor: &MouseCursor,
    ) {
        if !self.spectator.is_open {
            return;
        }
        let players = self.players();
        let layout = Layout::new(players.len());
        // It is smaller in narrow windows.
        let width = (layout.half + MARGIN) * 2.0;
        let unit = (window.height() / HEIGHT).min(window.width() / width);
        let pixels = painter.ctx().pixels_per_point();
        let at = |place: Pos2| window.center() + place.to_vec2() * unit;
        let draw_box = |rect: Rect, rounding: f32, color: Color32| {
            let rect = Rect::from_min_max(at(rect.min), at(rect.max));
            let rounding = CornerRadius::same((rounding * unit) as u8);
            painter.rect_filled(rect.round_to_pixels(pixels), rounding, color);
        };
        let write = |left: Pos2, text: String, size: f32, width: f32, is_chosen: bool| {
            let color = Color32::WHITE.gamma_multiply(if is_chosen { 1.0 } else { 0.5 });
            let font = FontId::proportional(size * LETTERS * unit);
            let mut job = text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = text::TextWrapping::truncate_at_width(width * unit);
            let galley = painter.layout_job(job);
            let place = at(left) - vec2(0.0, galley.size().y / 2.0);
            painter.galley(place.round_to_pixels(pixels), galley, color);
        };
        let chosen = self.spectator.choice(&players);
        let current = Color32::from_white_alpha(64);
        let all = Rect::from_center_size(Pos2::ZERO, vec2(layout.half, HALF) * 2.0);
        draw_box(all, 20.0, Color32::from_black_alpha(77));

        let button = layout.free_view();
        if self.follows.is_none() {
            draw_box(button, 20.0, current);
        }
        let place = button.left_center() + vec2(20.0, 0.0);
        let is_chosen = chosen == Some(Choice::Free);
        write(
            place,
            "Free-View".into(),
            20.0,
            button.width() - 20.0,
            is_chosen,
        );

        for (i, id) in players.iter().enumerate() {
            let rect = layout.player(i);
            if self.follows == Some(*id) {
                draw_box(rect, layout.rounding, current);
            }
            let x = layout.place(i).x;
            let middle = rect.center().y;
            let tee = at(pos2(x + 20.0, middle));
            let size = 64.0 * layout.tee * unit;
            let direction = vec2(1.0, 0.0);
            let pictures: &Pictures = &self.pictures;
            pictures.draw_portrait(painter, tee, size, Eyes::Normal, direction);
            let name = match self.own(*id) {
                Some(0) => "Your tee".into(),
                Some(_) => "Your dummy".into(),
                None => {
                    let name = names.iter().find(|n| n.0 == *id);
                    let name = name.map_or("nameless tee", |n| n.1.as_str());
                    // Both tees of a player have the same name.
                    let suffix = if id % 2 == 1 { " (dummy)" } else { "" };
                    format!("{name}{suffix}")
                }
            };
            let is_chosen = chosen == Some(Choice::Tee(*id));
            write(pos2(x + 50.0, middle), name, layout.font, 200.0, is_chosen);
        }
        let mouse = at(self.spectator.mouse.to_pos2());
        cursor.draw_game(painter, mouse, CURSOR * unit);
    }

    /// Where the player who is followed aims, whose view has this zoom
    pub(super) fn draw_followed_crosshair(
        &self,
        painter: &Painter,
        t: &Transform,
        client: &Client,
        zoom: f32,
        size: f32,
    ) {
        let id = self.follows.filter(|_| self.is_free && !self.menu);
        let is_on = client.variables.is_on("cl_spec_cursor");
        let Some(id) = id.filter(|_| is_on && !self.is_choosing()) else {
            return;
        };
        let Some((position, (_, old, new, progress))) = self.position(id).zip(self.between(id))
        else {
            return;
        };
        let [old, new] = [old, new].map(|c| c.input.target.map(|v| v as f32));
        let [old, new] = [old, new].map(|[x, y]| physics::vec2(x, y));
        let aim = mix(old, new, progress, f32::INFINITY);
        let (at, is_outside) = keep_inside(t.screen((position + aim * zoom).into()), t.window);
        let sprite = (
            Sheet::Game,
            crosshair(self.state(id).map(|s| s.tee.weapons.active)),
        );
        let tint = Color32::WHITE.gamma_multiply(if is_outside { 0.5 } else { 1.0 });
        // DDNet makes the diagonal of the picture that long.
        let size = Vec2::splat(CROSSHAIR * FRAC_1_SQRT_2 * size);
        self.pictures
            .draw_flat(painter, sprite, at, size, 0.0, tint);
    }
}

impl Editor {
    /// How far the player of a tee has zoomed
    pub(super) fn zoom_of(&self, id: usize) -> f32 {
        let own = self.play.as_ref().filter(|p| p.own(id).is_some());
        if let Some(play) = own {
            return play.zoom;
        }
        let mut testers = self.testers.iter();
        let client = testers.find(|(place, _)| *place as usize == id / 2);
        let peers = self.coop.as_ref().map(|c| &c.peers);
        let peer = client.zip(peers).and_then(|((_, c), peers)| peers.get(c));
        peer.and_then(|p| p.cursor).map_or(1.0, |c| c.view.zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_can_be_chosen() {
        for count in [1, 9, 16, 17, 32, 40, 64, 90, 128] {
            let players: Vec<usize> = (0..count).map(|i| i * 3).collect();
            let layout = Layout::new(count);
            let inside = Rect::from_center_size(Pos2::ZERO, vec2(layout.half, HALF) * 2.0);
            let mut menu = Menu::default();
            for (i, id) in players.iter().enumerate() {
                assert!(inside.contains_rect(layout.player(i)), "{i} of {count}");
                let middle = layout.player(i).center().to_vec2();
                menu.move_by(middle - menu.mouse, count);
                assert_eq!(menu.choice(&players), Some(Choice::Tee(*id)));
            }
            menu.move_by(vec2(-5000.0, -5000.0), count);
            assert_eq!(menu.choice(&players), Some(Choice::Free));
        }
    }

    #[test]
    fn crosshairs_stay_in_the_window() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0));
        let inside = pos2(150.0, 20.0);
        assert_eq!(keep_inside(inside, window), (inside, false));
        let outside = pos2(500.0, 50.0);
        assert_eq!(keep_inside(outside, window), (pos2(200.0, 50.0), true));
        let corner = pos2(-100.0, -150.0);
        assert_eq!(keep_inside(corner, window), (pos2(50.0, 0.0), true));
    }
}

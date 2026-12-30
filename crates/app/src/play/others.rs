//! Tees that the player cannot touch are see-through, as they are in another team or somebody is in
//! solo. This follows `CGameClient::IsOtherTeam`.

use super::Play;
use client::Client;
use eframe::egui::Painter;
use physics::TEAM_SUPER;

/// What decides whether two tees touch each other
#[derive(Clone, Copy)]
struct Side {
    solo: bool,
    team: usize,
}

impl Side {
    fn is_apart(self, other: Self) -> bool {
        let is_super = self.team == TEAM_SUPER || other.team == TEAM_SUPER;
        self.solo || other.solo || !is_super && self.team != other.team
    }
}

pub(super) struct Others {
    /// The tee that is played, unless the player only looks around
    own: Option<(usize, Side)>,
    /// How well the others can be seen, up to 1
    alpha: f32,
}

impl Others {
    pub fn are_apart(&self, play: &Play, id: usize) -> bool {
        let is_apart = |(own, side): (usize, Side)| own != id && side.is_apart(play.side(id));
        self.own.is_some_and(is_apart)
    }

    pub fn strength(&self, is_apart: bool) -> f32 {
        if is_apart { self.alpha } else { 1.0 }
    }

    /// Draws with the strength of those who are apart, or with all of it.
    pub fn painter(&self, painter: &Painter, is_apart: bool) -> Painter {
        let mut painter = painter.clone();
        painter.multiply_opacity(self.strength(is_apart));
        painter
    }
}

impl Play {
    fn side(&self, id: usize) -> Side {
        Side {
            solo: self.shown_core(id).is_some_and(|c| c.solo),
            team: self.game.team(id),
        }
    }

    pub(super) fn others(&self, client: &Client) -> Others {
        let plays = !self.is_free && self.resting.is_none();
        let id = self.ids[client.active()];
        Others {
            own: plays.then(|| (id, self.side(id))),
            alpha: client.variables.number("cl_show_others_alpha") as f32 / 100.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_and_other_teams_are_apart() {
        let side = |solo, team| Side { solo, team };
        assert!(!side(false, 0).is_apart(side(false, 0)));
        assert!(side(true, 0).is_apart(side(false, 0)));
        assert!(side(false, 0).is_apart(side(true, 0)));
        assert!(side(false, 0).is_apart(side(false, 1)));
        assert!(!side(false, TEAM_SUPER).is_apart(side(false, 1)));
    }
}

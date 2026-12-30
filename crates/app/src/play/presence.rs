//! Shows on the tees who writes in the chat and who looks around with the free camera, as DDNet
//! does: with three dots and with the skin of spectators.

use crate::app::Editor;
use crate::canvas::Transform;
use crate::tee::{Look, Pictures, Sheet};
use eframe::egui::{Color32, Painter, Vec2, vec2};
use session::net::Tool;

/// The three dots in emoticons.png
const DOTS: [u8; 4] = [0, 1, 1, 1];
const PLACE: Vec2 = vec2(24.0, -40.0);
const SIZE: f32 = 64.0;

/// The tees of those who write, and of those who spectate
#[derive(Default)]
pub struct Presence {
    typing: Vec<usize>,
    spectating: Vec<usize>,
}

impl Presence {
    fn add(&mut self, id: usize, types: bool, spectates: bool) {
        self.typing.extend(types.then_some(id));
        self.spectating.extend(spectates.then_some(id));
    }

    pub fn spectates(&self, id: usize) -> bool {
        self.spectating.contains(&id)
    }

    pub fn change_look(&self, id: usize, look: &mut Look) {
        look.spectates = self.spectates(id);
    }

    pub fn draw(&self, painter: &Painter, t: &Transform, pictures: &Pictures, id: usize, at: Vec2) {
        if self.typing.contains(&id) {
            let part = (Sheet::Emoticons, DOTS);
            let size = Vec2::splat(SIZE);
            pictures.draw(painter, t, part, at + PLACE, size, 0.0, Color32::WHITE);
        }
    }
}

impl Editor {
    pub fn presence(&self) -> Presence {
        let mut new = Presence::default();
        for (place, client) in &self.testers {
            let peer = self.coop.as_ref().and_then(|c| c.peers.get(client));
            if let Some(cursor) = peer.and_then(|p| p.cursor) {
                let id = *place as usize * 2;
                new.add(id, cursor.is_typing, cursor.tool == Tool::Spectate);
            }
        }
        let own = match &self.play {
            Some(play) => Some((play.ids[0], play.is_free)),
            None => self.doc.rest.id().map(|id| (id, false)),
        };
        if let Some((id, spectates)) = own {
            new.add(id, self.chat.is_open(), spectates);
        }
        new
    }
}

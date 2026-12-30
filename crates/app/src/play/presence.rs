//! What everybody does with their tees: who writes in the chat, which is shown with three dots like in
//! DDNet, and which tees are played at the moment.

use crate::app::Editor;
use crate::canvas::Transform;
use crate::tee::{Pictures, Sheet};
use eframe::egui::{Color32, Painter, Vec2, vec2};
use session::net::Tool;

/// The three dots in emoticons.png
const DOTS: [u8; 4] = [0, 1, 1, 1];
const PLACE: Vec2 = vec2(24.0, -40.0);
const SIZE: f32 = 64.0;

#[derive(Default)]
pub struct Presence {
    /// The tees of those who write
    typing: Vec<usize>,
    /// Those that somebody plays, and not only looks around or edits meanwhile
    controlled: Vec<usize>,
}

impl Presence {
    fn add(&mut self, id: usize, types: bool) {
        self.typing.extend(types.then_some(id));
    }

    pub fn controls(&self, id: usize) -> bool {
        self.controlled.contains(&id)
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
                new.add(id, cursor.is_typing);
                if cursor.tool == Tool::Play {
                    new.controlled.push(id + cursor.on_dummy as usize);
                }
            }
        }
        let own = match &self.play {
            Some(play) => Some(play.ids[0]),
            None => self.doc.rest.id(),
        };
        if let Some((play, client)) = self.play.as_ref().zip(self.ddnet.as_ref()) {
            let id = play.ids[client.active()];
            new.controlled.extend((!play.is_free).then_some(id));
        }
        if let Some(id) = own {
            new.add(id, self.chat.is_open());
        }
        new
    }
}

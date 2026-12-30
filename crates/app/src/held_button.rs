//! Makes buttons wait for as long as they are held. Only releasing the mouse somewhere else
//! cancels a click, while egui also does that after some time or movement.

use eframe::egui::*;

#[derive(Default)]
pub struct HeldButton {
    held: Option<Held>,
}

struct Held {
    /// Where it can be released
    area: Rect,
    can_be_dragged: bool,
}

/// Remembers that a widget only looks like it can be dragged, to keep drags from what is below.
pub fn is_only_clicked(response: &Response) {
    if response.is_pointer_button_down_on() {
        let id = response.id;
        response.ctx.data_mut(|d| d.insert_temp(key(), id));
    }
}

fn key() -> Id {
    Id::new("only clicked")
}

impl HeldButton {
    /// Has to see all input before egui does.
    pub fn update_input(&mut self, ctx: &Context, input: &mut RawInput) {
        match ctx.input(|i| i.pointer.press_origin()) {
            Some(at) if self.held.is_none() => self.held = Some(Held::find(ctx, at)),
            Some(_) => {}
            None => self.held = None,
        }
        let mut options = InputOptions::default();
        // On touch screens, holding opens menus.
        if !ctx.input(|i| i.any_touches()) {
            options.max_click_duration = f64::INFINITY;
        }
        if let Some(held) = &self.held {
            if !held.can_be_dragged {
                options.max_click_dist = f32::INFINITY;
            }
            let released = input.events.iter().position(|e| {
                matches!(e, Event::PointerButton { pos, pressed: false, .. } if !held.area.contains(*pos))
            });
            if let Some(index) = released {
                // Then every movement is too far.
                options.max_click_dist = -1.0;
                if let Event::PointerButton { pos, .. } = input.events[index] {
                    input.events.insert(index, Event::PointerMoved(pos));
                }
            }
        }
        ctx.options_mut(|o| o.input_options = options);
    }
}

impl Held {
    /// What was pressed in the last frame
    fn find(ctx: &Context, at: Pos2) -> Self {
        let ids = ctx.interaction_snapshot(|s| s.hovered.clone());
        let mut responses = ids.into_iter().filter_map(|id| ctx.read_response(id));
        let Some(pressed) = responses.find(|r| r.sense.senses_click()) else {
            return Self {
                area: Rect::EVERYTHING,
                can_be_dragged: true,
            };
        };
        let only_clicked = ctx.data(|d| d.get_temp::<Id>(key())) == Some(pressed.id);
        // egui also accepts clicks right next to a button.
        let distance = pressed.interact_rect.distance_to_pos(at);
        Self {
            area: pressed.interact_rect.expand(distance + 0.5),
            can_be_dragged: pressed.sense.senses_drag() && !only_clicked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: Rect = Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 120.0));

    /// Presses a button, follows a path and releases it at the end. Returns whether it was
    /// clicked and whether it was dragged.
    fn press(sense: Sense, only_clicked: bool, path: &[[f32; 2]]) -> (bool, bool) {
        let ctx = Context::default();
        let mut held = HeldButton::default();
        let mut time = 0.0;
        let (mut clicked, mut dragged) = (false, false);
        let mut frame = |event: Event| {
            // Longer than a click may take in egui
            time += 2.0;
            let mut input = RawInput {
                time: Some(time),
                events: vec![event],
                ..Default::default()
            };
            held.update_input(&ctx, &mut input);
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let response = ui.interact(BUTTON, Id::new("button"), sense);
                    if only_clicked {
                        is_only_clicked(&response);
                    }
                    clicked |= response.clicked();
                    dragged |= response.dragged();
                });
            });
        };
        let button = |at: [f32; 2], pressed| Event::PointerButton {
            pos: at.into(),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(Event::PointerMoved(path[0].into()));
        frame(Event::PointerMoved(path[0].into()));
        frame(button(path[0], true));
        for at in path {
            frame(Event::PointerMoved((*at).into()));
        }
        frame(button(path[path.len() - 1], false));
        frame(Event::PointerMoved(path[0].into()));
        (clicked, dragged)
    }

    #[test]
    fn only_leaving_a_button_cancels_a_click() {
        let inside = [[110.0, 110.0], [190.0, 115.0]];
        let outside = [[110.0, 110.0], [110.0, 122.0]];
        let back = [[110.0, 110.0], [300.0, 300.0], [150.0, 110.0]];
        for (sense, only_clicked) in [(Sense::click(), false), (Sense::click_and_drag(), true)] {
            let press = |path| press(sense, only_clicked, path);
            assert_eq!(press(&inside[..1]), (true, false));
            assert_eq!(press(&inside), (true, false));
            assert_eq!(press(&back), (true, false));
            assert!(!press(&outside).0);
        }
    }

    #[test]
    fn what_can_be_dragged_still_is() {
        let sense = Sense::click_and_drag();
        assert_eq!(press(sense, false, &[[110.0, 110.0]]), (true, false));
        let path = [[110.0, 110.0], [140.0, 110.0]];
        assert_eq!(press(sense, false, &path), (false, true));
    }
}

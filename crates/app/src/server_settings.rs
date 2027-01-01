//! The panel for the commands that a map gives to the server.

use crate::app::Editor;
use crate::widgets::*;
use ddmap::{Id, Setting};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    Align2, Area, Color32, FontId, Frame, Key, Modifiers, Order, Rect, ScrollArea, Sense, TextEdit,
    Ui, UiBuilder, vec2,
};
use session::Op;
use session::settings::{Entry, Line, MAX_LENGTH};
use std::ops::Range;

const ROW: f32 = 14.0;
/// Text of the list and the suggestions
const TEXT: f32 = 10.0;
const WRONG: Color32 = Color32::from_rgb(255, 140, 140);

/// What is shown for one map
#[derive(Default)]
pub struct State {
    input: String,
    selected: Option<Id>,
    /// Whether unknown commands can be entered
    unknown: bool,
    /// The input should get the keyboard, with the cursor at the end.
    focus: bool,
    suggestions: Suggestions,
}

#[derive(Default)]
struct Suggestions {
    chosen: Option<usize>,
    /// Shown even though nothing was typed yet
    forced: bool,
    /// Closed until something else is typed
    closed: bool,
    /// Where the cursor was. The input forgets it once the mouse is pressed on a suggestion.
    cursor: usize,
    /// Where they were shown in the last frame
    area: Option<Rect>,
}

impl State {
    pub fn focus(&mut self) {
        self.focus = true;
    }

    fn edit(&mut self, text: String) {
        self.input = text;
        self.focus = true;
        self.suggestions = Suggestions {
            closed: true,
            ..Default::default()
        };
    }
}

fn text(setting: &Setting) -> String {
    String::from_utf8_lossy(&setting.command).into_owned()
}

fn row_look(selected: bool) -> Look {
    match selected {
        true => Look::Selected,
        false => Look::Dim,
    }
}

fn byte_offset(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |c| c.0)
}

/// Replaces a part of the input. A command that needs more is followed by a space.
fn complete(input: &str, range: Range<usize>, word: &str) -> String {
    let (before, after) = (&input[..range.start], &input[range.end..]);
    let mut text = format!("{before}{word}{after}");
    let line = Line::parse(&text);
    let part = line.part_at(before.len());
    if after.is_empty() && line.command.is_some_and(|c| part < c.arguments.len()) {
        text.push(' ');
    }
    text
}

/// The edits that put `command` in the place of the selected one. Another setting about the same
/// thing is removed.
fn update(settings: &[Setting], selected: Id, command: &str, entry: &Entry) -> Vec<Op> {
    let mut ops = vec![];
    if let Entry::Replace(index) = entry {
        let other = settings[*index].id;
        if other != selected {
            ops.push(Op::RemoveSetting(other));
        }
    }
    ops.push(Op::SetSetting(Setting {
        id: selected,
        command: command.into(),
    }));
    ops
}

impl Editor {
    pub fn show_server_settings(&mut self, ui: &mut Ui, mut area: Rect) {
        let settings = &self.doc.session.map().settings;
        let state = &mut self.doc.server_settings;
        let selected = settings.iter().position(|s| Some(s.id) == state.selected);
        if selected.is_none() {
            state.selected = None;
        }

        // Keys are handled first, as the input would use them for itself.
        let id = ui.id().with("server setting");
        let typing = ui.memory(|m| m.has_focus(id));
        let free = typing || !ui.ctx().wants_keyboard_input();
        let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
        let move_up = free && pressed(Modifiers::ALT, Key::ArrowUp);
        let move_down = free && pressed(Modifiers::ALT, Key::ArrowDown);
        let mut change = typing && pressed(Modifiers::ALT, Key::Enter);
        let delete = !ui.ctx().wants_keyboard_input() && pressed(Modifiers::NONE, Key::Delete);
        let shown = state.suggestions.area.is_some();
        let [mut up, mut down, mut take] = [false; 3];
        if typing && pressed(Modifiers::COMMAND, Key::Space) {
            (state.suggestions.forced, state.suggestions.closed) = (true, false);
        }
        if typing && shown {
            up = pressed(Modifiers::NONE, Key::ArrowUp);
            down = pressed(Modifiers::NONE, Key::ArrowDown);
            take = pressed(Modifiers::NONE, Key::Tab)
                || (state.suggestions.chosen.is_some() && pressed(Modifiers::NONE, Key::Enter));
        }
        // The input has already lost the keyboard because of this key.
        if shown && pressed(Modifiers::NONE, Key::Escape) {
            (state.suggestions.forced, state.suggestions.closed) = (false, true);
            state.focus = true;
        }
        let mut add = typing && pressed(Modifiers::NONE, Key::Enter);

        let mut bar = area.cut_top(20.0).shrink(2.0);
        let line = Line::parse(&state.input);
        let commands: Vec<String> = settings.iter().map(text).collect();
        let entry = line.entry(commands.iter().map(String::as_str), state.unknown);
        let button = |rect: Rect, text, enabled, corners, tooltip| {
            let button = Button::new(text, Look::enabled(enabled), tooltip);
            let button = button.corners(corners).size(9.0);
            button.show(ui, rect, tooltip).clicked() && enabled
        };
        let tooltip = "[Delete] Delete the selected command from the command list.";
        let delete = button(
            bar.cut_right(25.0),
            icon::TRASH,
            selected.is_some(),
            Corners::All,
            tooltip,
        ) || (delete && selected.is_some());
        bar.cut_right(5.0);
        let last = settings.len().saturating_sub(1);
        let (can_up, can_down) = (
            selected.is_some_and(|i| i > 0),
            selected.is_some_and(|i| i < last),
        );
        let move_down = button(
            bar.cut_right(25.0),
            icon::SORT_DOWN,
            can_down,
            Corners::Right,
            "[Alt+Down] Move the selected command down.",
        ) || (move_down && can_down);
        let move_up = button(
            bar.cut_right(25.0),
            icon::SORT_UP,
            can_up,
            Corners::Left,
            "[Alt+Up] Move the selected command up.",
        ) || (move_up && can_up);
        bar.cut_right(5.0);
        let can_change =
            entry != Entry::Impossible && selected.is_some_and(|i| commands[i] != state.input);
        change |= button(
            bar.cut_right(25.0),
            icon::PENCIL,
            can_change,
            Corners::Right,
            "[Alt+Enter] Update the selected command based on the entered value.",
        );
        let (symbol, tooltip) = match entry {
            Entry::Replace(_) => (
                icon::ARROWS_ROTATE,
                "[Enter] Replace the corresponding command in the command list.",
            ),
            _ => (icon::PLUS, "[Enter] Add a command to the command list."),
        };
        let can_add = entry != Entry::Impossible;
        add |= button(bar.cut_right(25.0), symbol, can_add, Corners::Left, tooltip);
        bar.cut_right(5.0);
        let tooltip = "Disallow/allow unknown or invalid commands.";
        let unknown = Button::new("?", Look::selected(state.unknown), tooltip);
        if unknown
            .corners(Corners::Right)
            .show(ui, bar.cut_right(16.0), "unknown")
            .clicked()
        {
            state.unknown ^= true;
        }

        let old = state.input.clone();
        let output = ui
            .scope_builder(UiBuilder::new().max_rect(bar), |ui| {
                TextEdit::singleline(&mut state.input)
                    .id(id)
                    .hint_text("Command")
                    .font(FontId::proportional(TEXT))
                    .desired_width(bar.width())
                    .lock_focus(true)
                    .show(ui)
            })
            .inner;
        while state.input.len() > MAX_LENGTH {
            state.input.pop();
        }
        if state.input != old {
            state.suggestions.closed = false;
            state.suggestions.chosen = None;
        }
        if output.response.hovered() {
            let text = "Enter a server setting. Press ctrl+space to show available settings.";
            set_tooltip(ui.ctx(), text);
        }

        // What belongs at the cursor, or what is wrong
        if let Some(range) = output.cursor_range {
            state.suggestions.cursor = range.primary.index;
        }
        let cursor = byte_offset(&state.input, state.suggestions.cursor);
        let line = Line::parse(&state.input);
        let hint = area.cut_top(ROW);
        if !state.input.is_empty() {
            if let Some(command) = line.command {
                if !output.response.hovered() && output.response.has_focus() {
                    set_tooltip(ui.ctx(), command.help);
                }
            }
            show_hint(ui, hint, &line, cursor);
        }

        let (range, words) = line.suggestions(cursor);
        let focused = output.response.has_focus();
        let over = |r: Rect| ui.input(|i| i.pointer.latest_pos().is_some_and(|p| r.contains(p)));
        let used = focused || state.suggestions.area.is_some_and(over);
        let wanted = !state.input.is_empty() || state.suggestions.forced;
        // Nothing is left to complete once the word is there.
        let done = matches!(&words[..], [only] if state.input[range.clone()] == *only.text);
        let mut accepted = None;
        if used && wanted && !state.suggestions.closed && !words.is_empty() && !done {
            let count = words.len();
            let chosen = &mut state.suggestions.chosen;
            if down {
                *chosen = Some(chosen.map_or(0, |c| (c + 1) % count));
            }
            if up {
                *chosen = Some(chosen.map_or(count - 1, |c| (c + count - 1) % count));
            }
            *chosen = chosen.map(|c| c.min(count - 1));
            accepted = take.then_some(chosen.unwrap_or(0));
            let position = hint.left_bottom();
            let height = (area.height() - 10.0).max(3.0 * ROW);
            let shown = Area::new(id.with("suggestions"))
                .order(Order::Foreground)
                .fixed_pos(position)
                .show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ScrollArea::vertical().max_height(height).show(ui, |ui| {
                            for (i, word) in words.iter().enumerate() {
                                let size = vec2(bar.width() - 20.0, ROW);
                                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                                let look = row_look(*chosen == Some(i));
                                if *chosen == Some(i) || response.hovered() {
                                    let fill = look.fill(ui, response.hovered());
                                    ui.painter().rect_filled(rect, 2.0, fill);
                                }
                                if *chosen == Some(i) && (up || down) {
                                    response.scroll_to_me(None);
                                }
                                let text = |x: f32, text: &str, color| {
                                    let painter =
                                        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                    painter.text(
                                        rect.left_center() + vec2(x, 0.0),
                                        Align2::LEFT_CENTER,
                                        text,
                                        FontId::proportional(TEXT),
                                        color,
                                    )
                                };
                                let name = text(3.0, word.text, Color32::WHITE);
                                let after = name.right() - rect.left() + 10.0;
                                text(after.max(150.0), word.help, Color32::GRAY);
                                if response.clicked() {
                                    accepted = Some(i);
                                }
                            }
                        });
                    });
                });
            state.suggestions.area = Some(shown.response.rect);
        } else {
            state.suggestions.area = None;
            if !focused {
                state.suggestions.forced = false;
            }
        }
        if let Some(word) = accepted {
            let text = complete(&state.input, range, words[word].text);
            state.edit(text);
            // The next value may have suggestions as well.
            state.suggestions.closed = false;
        }
        if std::mem::take(&mut state.focus) {
            output.response.request_focus();
            let mut text = output.state;
            let end = CCursor::new(state.input.chars().count());
            text.cursor.set_char_range(Some(CCursorRange::one(end)));
            text.store(ui.ctx(), id);
        }

        // The list
        let mut clicked = None;
        ui.scope_builder(UiBuilder::new().max_rect(area.shrink(2.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let list = ScrollArea::vertical()
                .id_salt("settings")
                .auto_shrink(false);
            list.show_rows(ui, ROW, commands.len(), |ui, rows| {
                for i in rows {
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let is_selected = selected == Some(i);
                    if is_selected || response.hovered() {
                        let fill = row_look(is_selected).fill(ui, response.hovered());
                        ui.painter().rect_filled(rect, 2.0, fill);
                    }
                    let error = Line::parse(&commands[i]).error;
                    ui.painter()
                        .with_clip_rect(rect.intersect(ui.clip_rect()))
                        .text(
                            rect.left_center() + vec2(5.0, 0.0),
                            Align2::LEFT_CENTER,
                            &commands[i],
                            FontId::proportional(TEXT),
                            if error.is_some() {
                                WRONG
                            } else {
                                Color32::WHITE
                            },
                        );
                    if response.hovered() {
                        set_tooltip(ui.ctx(), &error.unwrap_or("Select this command.".into()));
                    }
                    if response.clicked() {
                        clicked = Some(i);
                    }
                }
            });
        });
        if let Some(i) = clicked {
            state.selected = Some(settings[i].id);
            // With Ctrl, only the selection changes.
            if state.input.is_empty() || !ui.input(|i| i.modifiers.command) {
                state.edit(commands[i].clone());
            }
        }

        // What was typed in this frame was not checked yet.
        let current = state.input == old;
        let input = old;
        let selected_id = state.selected;
        if add && can_add && current {
            let op = match entry {
                Entry::Replace(index) => Op::SetSetting(Setting {
                    id: settings[index].id,
                    command: input.into(),
                }),
                _ => {
                    let index = settings.len() as u32;
                    let id = self.doc.session.new_id();
                    let command = input.into();
                    let setting = Setting { id, command };
                    Op::InsertSetting { index, setting }
                }
            };
            let (label, id) = match &op {
                Op::InsertSetting { setting, .. } => ("Add server setting", setting.id),
                Op::SetSetting(setting) => ("Change server setting", setting.id),
                _ => unreachable!(),
            };
            self.doc.session.edit(label, op);
            self.doc.server_settings.edit(String::new());
            self.doc.server_settings.selected = Some(id);
        } else if let (true, Some(id)) = (change && can_change && current, selected_id) {
            let ops = update(settings, id, &input, &entry);
            self.doc.session.begin_group("Change server setting");
            for op in ops {
                self.doc.session.edit("Change server setting", op);
            }
            self.doc.session.end_group();
            self.doc.server_settings.edit(String::new());
        } else if let (Some(id), Some(index)) = (selected_id, selected) {
            if delete {
                self.doc
                    .session
                    .edit("Delete server setting", Op::RemoveSetting(id));
                let settings = &self.doc.session.map().settings;
                let next = settings.get(index).or(settings.last());
                let state = &mut self.doc.server_settings;
                state.selected = next.map(|s| s.id);
                state.input = next.map(text).unwrap_or_default();
            } else if move_up || move_down {
                let index = if move_up { index - 1 } else { index + 1 } as u32;
                let op = Op::MoveSetting { setting: id, index };
                self.doc.session.edit("Move server setting", op);
            }
        }
    }
}

/// Shows what a command needs, with the part at the cursor in white, or what is wrong with it.
fn show_hint(ui: &Ui, area: Rect, line: &Line, cursor: usize) {
    let painter = ui.painter().with_clip_rect(area);
    let mut at = area.left_center() + vec2(5.0, 0.0);
    let mut show = |text: &str, color| {
        let font = FontId::proportional(TEXT);
        at.x = painter
            .text(at, Align2::LEFT_CENTER, text, font, color)
            .right()
            + 5.0;
    };
    let part = line.part_at(cursor);
    let color = |i| {
        if i == part {
            Color32::WHITE
        } else {
            Color32::GRAY
        }
    };
    if let Some(command) = line.command {
        show(command.name, color(0));
        for (i, argument) in command.arguments.iter().enumerate() {
            show(&format!("<{}>", argument.name), color(i + 1));
        }
        if let Some(default) = command.default {
            show(&format!("(default: {default})"), Color32::GRAY);
        }
    }
    if let Some(error) = &line.error {
        show(error, WRONG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completing_keeps_the_rest() {
        assert_eq!(complete("tun", 0..3, "tune"), "tune ");
        assert_eq!(complete("tune grav", 5..9, "gravity"), "tune gravity ");
        assert_eq!(complete("tune grav 1", 5..9, "gravity"), "tune gravity 1");
        assert_eq!(complete("sv_h", 0..4, "sv_hit"), "sv_hit ");
        let bug = "grenade-doubleexplosion@ddnet.tw";
        assert_eq!(complete("mapbug g", 7..8, bug), format!("mapbug {bug}"));
    }

    #[test]
    fn cursors_are_between_characters() {
        assert_eq!(byte_offset("äb", 1), 2);
        assert_eq!(byte_offset("äb", 9), 3);
    }

    #[test]
    fn updating_removes_what_is_about_the_same() {
        let setting = |id, command: &str| Setting {
            id: Id(id),
            command: command.into(),
        };
        let settings = [setting(1, "sv_hit 0"), setting(2, "sv_deepfly 0")];
        let ops = |selected, entry| update(&settings, Id(selected), "sv_hit 1", &entry);
        let change = |id| Op::SetSetting(setting(id, "sv_hit 1"));
        assert_eq!(ops(1, Entry::Replace(0)), [change(1)]);
        let expected = [Op::RemoveSetting(Id(1)), change(2)];
        assert_eq!(ops(2, Entry::Replace(0)), expected);
        assert_eq!(ops(2, Entry::Add), [change(2)]);
    }
}

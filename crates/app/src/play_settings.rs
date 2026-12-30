//! The page for testing maps in the window with more settings. It starts with the values from
//! DDNet, and what is changed here only counts in the editor.

use crate::app::Editor;
use crate::more_settings::{below, heading, row};
use crate::settings::Settings;
use crate::widgets::{Choice, checkbox, set_tooltip};
use client::Value;
use eframe::egui::{DragValue, Response, Ui};

/// The settings on this page
const NAMES: &[&str] = &[
    "inp_mousesens",
    "ui_mousesens",
    "cl_antiping",
    "cl_antiping_players",
    "cl_antiping_weapons",
    "cl_antiping_grenade",
    "cl_antiping_percent",
    "cl_antiping_preinput",
    "cl_prediction_margin",
    "ed_smooth_own_tee",
    "cl_antiping_smooth",
    "ec_antiping_improved",
    "ec_antiping_stable_direction",
    "ec_antiping_negative_buffer",
    "ec_antiping_uncertainty_scale",
    "ec_fast_input",
    "ec_fast_input_mode",
    "ec_fast_input_amount",
    "ec_flux_input_amount",
    "ec_fast_input_others",
    "ec_cursor_opacity_spec",
    "cl_spec_cursor",
    "cl_nameplates_strong",
    "ed_show_controlled",
    "cl_show_others_alpha",
    "cl_text_entities",
    "cl_text_entities_size",
    "ec_reset_bindwheel_mouse",
    "cl_showhud",
    "cl_showhud_ddrace",
    "cl_showhud_jumps_indicator",
    "cl_showhud_dummy_actions",
    "cl_showhud_timer",
    "cl_showhud_spectator",
    "cl_showhud_player_position",
    "cl_showhud_player_speed",
    "cl_showhud_player_angle",
    "ec_showhud_player_checkpoint",
    "ec_showhud_player_compact",
    "ec_statistics_show_fps",
    "ec_statistics_show_ping",
    "ec_statistics_show_snap_rate",
    "snd_enable",
    "snd_volume",
    "snd_game",
    "snd_game_volume",
    "snd_gun",
    "snd_long_pain",
    "snd_nonactive_mute",
];

fn tip(response: Response, text: &str) {
    if response.hovered() {
        set_tooltip(&response.ctx, text);
    }
}

impl Editor {
    pub fn play_settings(&mut self, ui: &mut Ui, settings: &mut Settings, predicts: bool) {
        if !predicts {
            heading(ui, "View");
            let response = checkbox(ui, &mut settings.show_hitboxes, "Show pickup hitboxes");
            let text =
                "[{hitboxes}] A tee gets a pickup when the middle of the tee is inside its circle.";
            tip(response, text);
            let response = checkbox(ui, &mut settings.show_pings, "Show ping of others");
            tip(response, "In coop, next to their names while you test.");
        }
        let variables = &mut self.ddnet().variables;
        let get = |name: &str| variables.number(name) as i32;
        let before: Vec<_> = NAMES.iter().map(|name| get(name)).collect();
        let mut values = before.clone();
        {
            let mut page = Page {
                values: &mut values,
                variables,
            };
            match predicts {
                true => page.show_prediction(ui),
                false => page.show_game(ui),
            }
        }
        for ((name, old), new) in NAMES.iter().zip(before).zip(values) {
            if old != new {
                variables.set_number(name, new);
                settings.ddnet.insert(name.to_string(), new);
            }
        }
        ui.add_space(6.0);
        ui.add_enabled_ui(!settings.ddnet.is_empty(), |ui| {
            let reset = ui.button("Reset to DDNet");
            if reset.clicked() {
                settings.ddnet.clear();
                let original = self.ddnet_defaults();
                let variables = &mut self.ddnet().variables;
                for (name, value) in NAMES.iter().zip(original) {
                    variables.set_number(name, value);
                }
            }
            tip(reset, "Use the values from your DDNet settings again.");
        });
        if let Some(play) = &mut self.play {
            play.settings_changed();
        }
    }

    fn ddnet_defaults(&self) -> Vec<i32> {
        let client = crate::console::read_client();
        let get = |name: &&str| client.variables.number(name) as i32;
        NAMES.iter().map(get).collect()
    }
}

struct Page<'a> {
    values: &'a mut Vec<i32>,
    variables: &'a client::Variables,
}

impl Page<'_> {
    fn value(&mut self, name: &str) -> &mut i32 {
        let i = NAMES.iter().position(|n| *n == name);
        &mut self.values[i.expect("listed in NAMES")]
    }

    fn switch(&mut self, ui: &mut Ui, name: &str, label: &str, text: &str) -> bool {
        let value = self.value(name);
        let mut is_on = *value != 0;
        let response = checkbox(ui, &mut is_on, label);
        if response.changed() || is_on != (*value != 0) {
            *value = is_on as i32;
        }
        tip(response, text);
        is_on
    }

    fn number(&mut self, ui: &mut Ui, name: &str, label: &str, suffix: &str, text: &str) {
        let range = match self.variables.get(name).map(|v| &v.value) {
            Some(Value::Int { min, max, .. }) => *min..=*max,
            _ => 0..=100,
        };
        row(ui, label, |ui| {
            let field = DragValue::new(self.value(name)).range(range).suffix(suffix);
            tip(ui.add(field), text);
        });
    }

    fn show_game(&mut self, ui: &mut Ui) {
        let text = "How well the cursor in the middle of the free view can be seen (ec_cursor_opacity_spec).";
        self.number(ui, "ec_cursor_opacity_spec", "Free view cursor", "%", text);
        let text = "Show where the player you follow aims.";
        self.switch(ui, "cl_spec_cursor", "Cursor of who you follow", text);
        let text = "How well others can be seen while you or they are in solo, or in another team (cl_show_others_alpha).";
        self.number(ui, "cl_show_others_alpha", "Others in solo", "%", text);
        let text = "The numbers of teleporters, switches and speedups, when entities are shown (cl_text_entities).";
        if self.switch(ui, "cl_text_entities", "Numbers on tiles", text) {
            let text = "How big these numbers are (cl_text_entities_size).";
            self.number(ui, "cl_text_entities_size", "Size of numbers", "%", text);
        }
        let text = "Show a gamepad above every tee that somebody plays right now.";
        self.switch(ui, "ed_show_controlled", "Mark controlled tees", text);
        let hooks = self.value("cl_nameplates_strong");
        row(ui, "Strong/weak hook", |ui| {
            for (value, label, text) in [
                (0, "Off", "Do not show who has the strong hook."),
                (
                    1,
                    "Icons",
                    "Show above others whether your hook is strong or weak against theirs.",
                ),
                (
                    2,
                    "Numbers",
                    "Also show the order of all hooks. Higher numbers are stronger.",
                ),
            ] {
                let response = ui.choice(*hooks == value, label);
                if response.clicked() {
                    *hooks = value;
                }
                tip(response, text);
            }
        });

        heading(ui, "Mouse");
        let text = "How fast the crosshair moves (inp_mousesens).";
        self.number(ui, "inp_mousesens", "Ingame mouse sens.", "", text);
        let text = "How fast the cursor of the emote wheel moves (ui_mousesens).";
        self.number(ui, "ui_mousesens", "UI mouse sens.", "", text);
        let label = "Bind wheel starts in the middle";
        let text = "Move the cursor back to the middle whenever the bind wheel opens.";
        self.switch(ui, "ec_reset_bindwheel_mouse", label, text);

        heading(ui, "HUD");
        let is_on = self.switch(
            ui,
            "cl_showhud",
            "Show HUD",
            "Show what your tee has and does.",
        );
        below(ui, is_on, |ui| {
            ui.columns(2, |sides| {
                let [left, right] = sides else { return };
                let text = "Weapons, endless hook, jetpack, freeze and so on.";
                self.switch(left, "cl_showhud_ddrace", "Weapons and abilities", text);
                let text = "The jumps you have, and which of them are used.";
                self.switch(left, "cl_showhud_jumps_indicator", "Jumps", text);
                let text = "Whether the dummy copies your moves or hammers.";
                self.switch(left, "cl_showhud_dummy_actions", "Dummy actions", text);
                let text = "The time since you went through the start.";
                self.switch(left, "cl_showhud_timer", "Race time", text);
                let text = "Whether you are in the free view, or whom you follow.";
                self.switch(left, "cl_showhud_spectator", "Free view", text);
                let text = "Where your tee is, in tiles.";
                self.switch(right, "cl_showhud_player_position", "Position", text);
                let text = "How fast your tee is, in tiles per second.";
                self.switch(right, "cl_showhud_player_speed", "Speed", text);
                let text = "Where your tee aims, in degrees.";
                self.switch(right, "cl_showhud_player_angle", "Angle", text);
                let text = "The last checkpoint of a teleporter, on maps that have them.";
                self.switch(right, "ec_showhud_player_checkpoint", "Checkpoint", text);
                let text = "Show position, speed, angle and checkpoint in less space.";
                self.switch(right, "ec_showhud_player_compact", "Compact", text);
            });
        });

        heading(ui, "Stats");
        ui.columns(2, |sides| {
            let [left, right] = sides else { return };
            let text = "Frames per second, at the top while you test.";
            self.switch(left, "ec_statistics_show_fps", "FPS", text);
            let text = "How often the host sends the game in a second. Only in coop.";
            self.switch(left, "ec_statistics_show_snap_rate", "Snap rate", text);
            let text =
                "How long messages need to the host and back, in milliseconds. Only in coop.";
            self.switch(right, "ec_statistics_show_ping", "Ping", text);
        });

        heading(ui, "Sounds");
        let is_on = self.switch(ui, "snd_enable", "Sounds", "Play sounds while testing.");
        below(ui, is_on, |ui| {
            let text = "The volume of everything (snd_volume).";
            self.number(ui, "snd_volume", "Volume", "%", text);
            let is_on = self.switch(
                ui,
                "snd_game",
                "Game sounds",
                "Jumps, hooks, weapons and so on.",
            );
            below(ui, is_on, |ui| {
                let text = "The volume of the game (snd_game_volume).";
                self.number(ui, "snd_game_volume", "Game volume", "%", text);
                let text = "The sound of shooting with weapons.";
                self.switch(ui, "snd_gun", "Weapon sounds", text);
                let text = "The sound of a tee that shoots while it is frozen.";
                self.switch(ui, "snd_long_pain", "Pain in freeze", text);
            });
            let text = "No sounds while another window is active.";
            self.switch(ui, "snd_nonactive_mute", "Mute when inactive", text);
        });
    }

    fn show_prediction(&mut self, ui: &mut Ui) {
        heading(ui, "AntiPing");
        let text = "Show others in coop where they probably are now, instead of where they were when the message was sent.";
        let is_on = self.switch(ui, "cl_antiping", "AntiPing", text);
        let mut predicts = false;
        below(ui, is_on, |ui| {
            let players = self.value("cl_antiping_players");
            row(ui, "Predict players", |ui| {
                for (value, label, text) in [
                    (0, "Off", "Only predict weapons."),
                    (1, "All", "Predict everybody."),
                    (
                        2,
                        "Interact",
                        "Only predict those that your tee hooks, that hook it, or that are close to it.",
                    ),
                ] {
                    let chosen = (*players).min(2) == value;
                    let response = ui.choice(chosen, label);
                    if response.clicked() && !chosen {
                        *players = value;
                    }
                    tip(response, text);
                }
                if *players >= 2 {
                    let mut frozen = *players == 3;
                    let response = checkbox(ui, &mut frozen, "Frozen too");
                    *players = if frozen { 3 } else { 2 };
                    tip(response, "Also predict everybody who is frozen.");
                }
            });
            predicts = *players > 0;
            let text = "Show lasers, bullets and what entities shoot as early as your own tee.";
            let weapons = self.switch(ui, "cl_antiping_weapons", "Predict weapons", text);
            below(ui, weapons, |ui| {
                let text = "Show grenades as early as your own tee.";
                self.switch(ui, "cl_antiping_grenade", "Predict grenades", text);
            });
            let text =
                "How much of your ping is predicted for others. Less is smoother, but later.";
            self.number(ui, "cl_antiping_percent", "Amount", "%", text);
        });
        let text = "Send your keys earlier, which helps when the ping changes a lot.";
        self.number(ui, "cl_prediction_margin", "Prediction margin", " ms", text);

        let text = "Let your own tee glide to the right place when somebody moves it, instead of jumping there as in DDNet. It is harder to control.";
        self.switch(ui, "ed_smooth_own_tee", "Smooth own tee", text);

        heading(ui, "AntiPing smoothing");
        ui.add_enabled_ui(is_on && predicts, |ui| {
            let smooth = self.value("cl_antiping_smooth");
            let mut smooths = *smooth != 0;
            smooths |= *self.value("ec_antiping_improved") != 0;
            let response = checkbox(ui, &mut smooths, "Smoothing");
            if response.clicked() {
                *self.value("cl_antiping_smooth") = smooths as i32;
                *self.value("ec_antiping_improved") = smooths as i32;
            }
            let text = "Show others closer to where they really were after they did something unexpected, and let them glide there.";
            tip(response, text);
            below(ui, smooths, |ui| {
                let text = "Keep predicting along the way somebody keeps moving. Others are shown earlier.";
                let label = "Optimistic in stable direction";
                self.switch(ui, "ec_antiping_stable_direction", label, text);
                let text = "Be careful for longer after several surprises. This helps in gores.";
                let label = "Remember instability for longer";
                self.switch(ui, "ec_antiping_negative_buffer", label, text);
                let text = "How long a surprise makes others less certain, compared to your ping.";
                let label = "Uncertainty duration";
                self.number(ui, "ec_antiping_uncertainty_scale", label, "%", text);
            });
        });

        heading(ui, "Fast input");
        let text = "Show your own tee earlier than the next tick.";
        let is_on = self.switch(ui, "ec_fast_input", "Fast input", text);
        below(ui, is_on, |ui| {
            let mode = self.value("ec_fast_input_mode");
            row(ui, "Mode", |ui| {
                ui.choice_value(mode, 0, "Classic");
                ui.choice_value(mode, 1, "Flux");
            });
            let (name, suffix) = match *mode {
                0 => ("ec_fast_input_amount", " ms"),
                _ => ("ec_flux_input_amount", "% of a tick"),
            };
            self.number(ui, name, "Amount", suffix, "How much earlier.");
            let text = "Show other tees earlier as well.";
            self.switch(ui, "ec_fast_input_others", "Also for others", text);
        });
    }
}

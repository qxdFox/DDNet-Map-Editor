//! The page for testing maps in the window with more settings. It starts with the values from
//! DDNet, and what is changed here only counts in the editor.

use crate::app::Editor;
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
    "cl_prediction_margin",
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
];

fn tip(response: Response, text: &str) {
    if response.hovered() {
        set_tooltip(&response.ctx, text);
    }
}

impl Editor {
    pub fn play_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        ui.strong("View");
        let response = checkbox(ui, &mut settings.show_hitboxes, "Show pickup hitboxes");
        let text =
            "[{hitboxes}] A tee gets a pickup when the middle of the tee is inside its circle.";
        tip(response, text);
        ui.separator();
        let variables = &mut self.ddnet().variables;
        let get = |name: &str| variables.number(name) as i32;
        let before: Vec<_> = NAMES.iter().map(|name| get(name)).collect();
        let mut values = before.clone();
        {
            let mut page = Page {
                values: &mut values,
                variables,
            };
            page.show(ui);
        }
        for ((name, old), new) in NAMES.iter().zip(before).zip(values) {
            if old != new {
                variables.set_number(name, new);
                settings.ddnet.insert(name.to_string(), new);
            }
        }
        ui.separator();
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
        ui.horizontal(|ui| {
            ui.label(label);
            let field = DragValue::new(self.value(name)).range(range).suffix(suffix);
            tip(ui.add(field), text);
        });
    }

    fn show(&mut self, ui: &mut Ui) {
        ui.strong("Mouse");
        let text = "How fast the crosshair moves (inp_mousesens).";
        self.number(ui, "inp_mousesens", "Ingame mouse sens.", "", text);
        let text = "How fast the cursor of the emote wheel moves (ui_mousesens).";
        self.number(ui, "ui_mousesens", "UI mouse sens.", "", text);
        ui.separator();

        ui.strong("AntiPing");
        let text = "Show others in coop where they probably are now, instead of where they were when the message was sent.";
        let is_on = self.switch(ui, "cl_antiping", "AntiPing", text);
        let mut predicts = false;
        ui.add_enabled_ui(is_on, |ui| {
            let players = self.value("cl_antiping_players");
            ui.horizontal(|ui| {
                ui.label("Predict players");
                for (value, label, text) in [
                    (0, "Off", "Only predict weapons."),
                    (1, "All", "Predict everybody."),
                    (2, "Interact", "Only predict those that your tee hooks, that hook it, or that are close to it."),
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
            ui.add_enabled_ui(weapons, |ui| {
                let text = "Show grenades as early as your own tee.";
                self.switch(ui, "cl_antiping_grenade", "Predict grenades", text);
            });
            let text = "How much of your ping is predicted for others. Less is smoother, but later.";
            self.number(ui, "cl_antiping_percent", "Amount", "%", text);
        });
        let text = "Send your keys earlier, which helps when the ping changes a lot.";
        self.number(ui, "cl_prediction_margin", "Prediction margin", " ms", text);
        ui.separator();

        ui.strong("AntiPing smoothing");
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
            ui.add_enabled_ui(smooths, |ui| {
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
        ui.separator();

        ui.strong("Fast input");
        let text = "Show your own tee earlier than the next tick.";
        let is_on = self.switch(ui, "ec_fast_input", "Fast input", text);
        ui.add_enabled_ui(is_on, |ui| {
            let mode = self.value("ec_fast_input_mode");
            ui.horizontal(|ui| {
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

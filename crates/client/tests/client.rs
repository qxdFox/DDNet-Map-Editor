//! Runs commands and keys like DDNet's client.

use client::{Action, Client, Slot};
use physics::{Input, vec2};
use std::collections::HashMap;

fn client(files: &[(&str, &str)]) -> Client {
    let files: HashMap<String, String> = files
        .iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect();
    Client::new(Box::new(move |name| files.get(name).cloned()))
}

fn press(client: &mut Client, key: &str) {
    client.key(key, true);
    client.key(key, false);
}

fn number(client: &Client, name: &str) -> i64 {
    client.variables.number(name)
}

/// The next input of the player and the dummy
fn tick(client: &mut Client) -> [Input; 2] {
    client.tick([Some(vec2(0.0, 0.0)), Some(vec2(100.0, 50.0))], true)
}

#[test]
fn settings_are_read_and_limited() {
    let config = "inp_mousesens 145\r\nplayer_name \"a \\\"b\\\" \\\\\"\r\n# comment\r\ncl_direction_size 5000\r\nno_such_setting 3";
    let mut c = client(&[
        ("settings_ddnet.cfg", config),
        (
            "settings_entity.cfg",
            "ec_fast_input 1\nec_fast_input_mode 1",
        ),
    ]);
    assert_eq!(number(&c, "inp_mousesens"), 145);
    assert_eq!(c.variables.get("player_name").unwrap().text(), "a \"b\" \\");
    assert_eq!(number(&c, "cl_direction_size"), 100);
    assert_eq!(c.fast_input(), [1.0, 0.0]);
    assert!(c.lines.is_empty());
    c.run("CL_DUMMY_HAMMER 1; cl_dummy_hammer; cl_dummy_hammer 7; cl_dummy_hammer");
    assert_eq!(c.lines, ["Value: 1", "Value: 1"]);
    c.lines.clear();
    c.run("nonsense; bind; exec x; cl_mouse_max_distance 5#0");
    assert_eq!(
        c.lines,
        [
            "No such command: nonsense.",
            "Invalid arguments. Usage: bind s[key] ?r[command]",
            "failed to open 'x'",
        ]
    );
    assert_eq!(number(&c, "cl_mouse_max_distance"), 5);
    c.run("cl_hook_coll_color_no_coll red");
    assert_eq!(number(&c, "cl_hook_coll_color_no_coll"), 0x00ff80);
    c.run("cl_hook_coll_color_no_coll $0f0; reset cl_mouse_max_distance");
    assert_eq!(number(&c, "cl_hook_coll_color_no_coll"), 0x55ff80);
    assert_eq!(number(&c, "cl_mouse_max_distance"), 400);
}

#[test]
fn toggles_change_between_two_values() {
    let mut c = client(&[]);
    c.run("bind a toggle cl_mouse_max_distance 350 2; bind b \"+toggle cl_mouse_max_distance 5 6; +jump\"");
    // Without quotes, the semicolon ends the bind.
    c.run("bind c toggle cl_dummy_hammer 0 1; bind d echo hi");
    let mut seen = vec![];
    for _ in 0..3 {
        press(&mut c, "a");
        seen.push(number(&c, "cl_mouse_max_distance"));
    }
    assert_eq!(seen, [350, 2, 350]);
    assert!(c.key("b", true));
    assert_eq!(number(&c, "cl_mouse_max_distance"), 5);
    assert!(tick(&mut c)[0].jump);
    c.key("b", false);
    assert_eq!(number(&c, "cl_mouse_max_distance"), 6);
    assert!(!tick(&mut c)[0].jump);
    press(&mut c, "c");
    assert_eq!(number(&c, "cl_dummy_hammer"), 1);
    press(&mut c, "d");
    assert_eq!(
        c.take_actions(),
        [Action::Echo("hi".into(), [127, 199, 255])]
    );
}

#[test]
fn binds_follow_the_modifiers() {
    let mut c = client(&[]);
    c.run("unbindall; bind a echo 1; bind shift+a echo 2; bind CTRL+MouseWheelUp zoom+; bind x \"say \\\"hi\\\"\"");
    let echo = |c: &mut Client| match &c.take_actions()[..] {
        [Action::Echo(text, _)] => text.clone(),
        other => panic!("{other:?}"),
    };
    press(&mut c, "a");
    assert_eq!(echo(&mut c), "1");
    c.key("lshift", true);
    press(&mut c, "a");
    assert_eq!(echo(&mut c), "2");
    c.key("lctrl", true);
    assert!(!c.key("a", true));
    c.key("a", false);
    c.key("lshift", false);
    // Without a bind of its own for ctrl
    press(&mut c, "a");
    assert_eq!(echo(&mut c), "1");
    press(&mut c, "mousewheelup");
    assert_eq!(c.take_actions(), [Action::Zoom(1.0)]);
    c.key("lctrl", false);
    assert!(!c.key("mousewheelup", true));
    c.run("binds; bind a; unbind a; bind a; bind escape kill");
    assert_eq!(
        c.lines[c.lines.len() - 3..],
        [
            "bind a \"echo 1\"",
            "a is not bound",
            "key 'escape' not found",
        ]
    );
    assert!(c.lines.iter().any(|l| *l == "bind x \"say \\\"hi\\\"\""));
    assert_eq!(Slot::parse("shift+ctrl+a").unwrap().name(), "ctrl+shift+a");
}

#[test]
fn a_bind_that_needs_a_modifier_ends_with_it() {
    let mut c = client(&[("settings_ddnet.cfg", "bind shift+q +hook")]);
    c.key("lshift", true);
    c.key("q", true);
    assert!(tick(&mut c)[0].hook);
    c.key("lshift", false);
    assert!(!tick(&mut c)[0].hook);
}

#[test]
fn files_can_change_binds() {
    let files = [
        (
            "on.cfg",
            "bind mouse1 \"+fire;+toggle cl_dummy_hammer 1 0\"\nbind p exec Binds\\off file.cfg",
        ),
        (
            "Binds\\off file.cfg",
            "bind mouse1 +fire\ndummy_reset\nexec Binds\\off file.cfg",
        ),
    ];
    let mut c = client(&files);
    c.run("exec on.cfg");
    c.key("mouse1", true);
    assert_eq!(number(&c, "cl_dummy_hammer"), 1);
    c.key("mouse1", false);
    assert_eq!(number(&c, "cl_dummy_hammer"), 0);
    press(&mut c, "p");
    assert_eq!(c.bind("mouse1"), Some("+fire"));
}

#[test]
fn the_dummy_copies_moves() {
    let mut c = client(&[]);
    tick(&mut c);
    c.run("cl_dummy_copy_moves 1");
    c.set_aim([30.0, -5.0]);
    for key in ["d", "space", "mouse1", "mouse2"] {
        c.key(key, true);
    }
    let [own, dummy] = tick(&mut c);
    assert_eq!(
        (own.direction, own.jump, own.hook, own.fire),
        (1, true, true, 1)
    );
    assert_eq!(own, dummy);
    c.run("cl_dummy_copy_moves 0");
    for key in ["d", "space", "mouse1", "mouse2"] {
        c.key(key, false);
    }
    // It keeps on doing that until it is reset.
    let [own, dummy] = tick(&mut c);
    assert_eq!((own.direction, own.hook), (0, false));
    assert_eq!((dummy.direction, dummy.hook, dummy.fire), (1, true, 1));
    c.run("dummy_reset");
    let dummy = tick(&mut c)[1];
    assert_eq!((dummy.direction, dummy.jump, dummy.hook), (0, false, false));
    assert_eq!(dummy.fire & 1, 0);
}

#[test]
fn the_dummy_hammers_twice_a_second() {
    let mut c = client(&[]);
    c.run("cl_dummy_hammer 1");
    let mut fire = 0;
    let mut hits = vec![];
    for i in 0..60 {
        let dummy = tick(&mut c)[1];
        if dummy.fire != fire {
            hits.push(i);
            assert_eq!((dummy.fire & 1, dummy.wanted_weapon), (1, 1));
            assert_eq!(dummy.target, [-100, -50]);
        }
        fire = dummy.fire;
    }
    assert_eq!(hits, [0, 25, 50]);
    c.run("cl_dummy_hammer 0");
    assert_eq!(tick(&mut c)[1].fire & 1, 0);
}

#[test]
fn the_dummy_can_be_controlled_by_settings() {
    let mut c = client(&[]);
    c.run("cl_dummy_control 1; cl_dummy_jump 1; cl_dummy_fire 1; cl_dummy_hook 1");
    let dummy = tick(&mut c)[1];
    assert_eq!((dummy.jump, dummy.hook, dummy.fire), (true, true, 1));
    c.run("cl_dummy_jump 0; cl_dummy_fire 0; cl_dummy_hook 0");
    let dummy = tick(&mut c)[1];
    assert_eq!((dummy.jump, dummy.hook, dummy.fire & 1), (false, false, 0));
}

#[test]
fn switching_to_the_dummy_keeps_what_the_player_does() {
    let mut c = client(&[]);
    c.set_aim([10.0, 20.0]);
    c.key("d", true);
    tick(&mut c);
    c.run("cl_dummy_resetonswitch 0; toggle cl_dummy 0 1");
    assert_eq!(c.active(), 1);
    let [player, dummy] = tick(&mut c);
    assert_eq!((player.direction, dummy.direction), (1, 0));
    // Each has its own mouse.
    assert_eq!((player.target, dummy.target), ([10, 20], [100, 0]));
    // Without a dummy there is nothing to switch to.
    c.tick([None; 2], false);
    assert_eq!(c.active(), 0);
}

#[test]
fn a_prediction_changes_nothing() {
    let mut c = client(&[]);
    c.run("cl_dummy_copy_moves 1");
    c.key("mouse1", true);
    let positions = [Some(vec2(0.0, 0.0)); 2];
    let expected = c.predict(2, positions, true);
    assert_eq!(expected, c.predict(2, positions, true));
    assert_eq!(expected[0], c.tick(positions, true));
    assert_eq!(expected[1], c.tick(positions, true));
}

#[test]
fn keys_that_go_up_in_a_menu_stay_held() {
    let mut c = client(&[]);
    c.key("a", true);
    c.forget_key("a");
    assert_eq!(tick(&mut c)[0].direction, -1);
    press(&mut c, "a");
    assert_eq!(tick(&mut c)[0].direction, 0);
    c.key("a", true);
    c.forget_all();
    assert_eq!(tick(&mut c)[0].direction, -1);
}

#[test]
fn keys_do_nothing_while_spectating() {
    let mut c = client(&[]);
    c.set_aim([50.0, 60.0]);
    c.key("d", true);
    let before = tick(&mut c)[0];
    assert_eq!(before.direction, 1);
    c.hold(true);
    c.key("d", false);
    c.key("a", true);
    press(&mut c, "mouse1");
    press(&mut c, "2");
    c.set_aim([5.0, 6.0]);
    assert_eq!(tick(&mut c)[0], before);
    // DDNet does not notice either that the key is not held any more.
    c.hold(false);
    let input = tick(&mut c)[0];
    assert_eq!((input.direction, input.fire), (1, before.fire));
    assert_eq!((input.target, input.wanted_weapon), ([5, 6], 2));
}

#[test]
fn keys_work_again_when_a_test_was_left_while_spectating() {
    let mut c = client(&[]);
    c.key("a", true);
    tick(&mut c);
    c.hold(true);
    let controls = c.pause();
    assert_eq!(controls.still()[0].direction, 0);
    c.resume(controls);
    assert_eq!(tick(&mut c)[0].direction, 0);
    c.key("d", true);
    assert_eq!(tick(&mut c)[0].direction, 1);
}

#[test]
fn shots_go_where_the_mouse_was() {
    let mut c = client(&[]);
    for (exact, expected) in [(0, [5, 6]), (1, [50, 60])] {
        c.run(&format!("cl_sub_tick_aiming {exact}"));
        c.set_aim([50.0, 60.0]);
        press(&mut c, "mouse1");
        c.set_aim([5.0, 6.0]);
        assert_eq!(tick(&mut c)[0].target, expected);
        assert_eq!(tick(&mut c)[0].target, [5, 6]);
    }
}

#[test]
fn fast_input_has_two_ways_to_count() {
    let mut c = client(&[]);
    assert_eq!(c.fast_input(), [0.0; 2]);
    c.run("ec_fast_input 1; ec_fast_input_amount 30; ec_flux_input_amount 154");
    assert_eq!(c.fast_input(), [1.5, 0.0]);
    c.run("ec_fast_input_others 1");
    assert_eq!(c.fast_input(), [1.5, 1.5]);
    c.run("ec_fast_input_mode 1");
    assert_eq!(c.fast_input(), [1.54, 1.0]);
    c.run("ec_flux_input_others_uncapped 1");
    assert_eq!(c.fast_input(), [1.54, 1.54]);
}

#[test]
fn every_default_bind_is_known() {
    let mut c = client(&[]);
    for key in client::KEYS {
        press(&mut c, key);
    }
    let unknown: Vec<_> = c
        .lines
        .iter()
        .filter(|l| l.text.starts_with("No such"))
        .collect();
    assert!(unknown.is_empty(), "{unknown:?}");
}

#[test]
fn the_console_completes_names() {
    let c = client(&[]);
    let found = c.complete("cl_dummy_ha");
    assert_eq!((found.start, found.names), (0, vec!["cl_dummy_hammer"]));
    let found = c.complete("echo \"a;b\"; toggle  dummy_ham");
    assert_eq!((found.start, found.names), (20, vec!["cl_dummy_hammer"]));
    assert_eq!(c.complete("zo").names[..3], ["zoom", "zoom+", "zoom-"]);
    assert!(c.complete("echo zo").names.is_empty());
    assert!(c.complete("toggle cl_dummy 0").names.is_empty());
    assert!(c.help("cl_dummy_hammer 1").unwrap().ends_with("(0 to 1)"));
    assert_eq!(c.help("nothing"), None);
    let settings = c.complete("toggle ");
    assert_eq!(settings.start, 7);
    assert!(settings.names.contains(&"cl_dummy_hammer") && !settings.names.contains(&"echo"));
    let found = c.complete("bind shift+mousew");
    assert_eq!((found.start, found.names[0]), (11, "mousewheelup"));
    // The best ones are first: what is typed is early in them, then they are short.
    let hammer = c.complete("hammer");
    assert_eq!(hammer.names, ["cl_dummy_hammer"]);
    let names = c.complete("dummy").names;
    assert_eq!(
        names[..3],
        ["dummy_reset", "dummy_connect", "dummy_disconnect"]
    );
}

#[test]
fn settings_without_effect_are_silent_and_never_suggested() {
    let mut c = client(&[]);
    c.run("cl_showfps 1; toggle cl_showfps 0 1; +toggle cl_nameplates_clan 0 1; reset cl_showfps; screenshot");
    assert!(c.lines.is_empty(), "{:?}", c.lines);
    assert!(c.complete("cl_showfps").names.is_empty());
    assert!(
        c.help("cl_showfps 1")
            .unwrap()
            .ends_with("no effect in the editor")
    );
    c.run("cmdlist");
    let list = &c.lines[0].text;
    assert!(list.contains("cl_show_direction") && !list.contains("cl_showfps"));
}

#[test]
fn echo_has_the_color_of_its_setting() {
    let mut c = client(&[]);
    c.run("cl_message_client_color red; echo a; cl_message_client_color green; message &00b");
    let expected = [
        Action::Echo("a".into(), [255, 1, 1]),
        Action::Echo("&00b".into(), [1, 255, 1]),
    ];
    assert_eq!(c.take_actions(), expected);
    assert_eq!(c.lines[1].color, Some([1, 255, 1]));
}

#[test]
fn color_codes_change_parts_of_a_text() {
    let parts = client::color_codes("a &00b&500c&x & &1 d&é");
    let expected = [
        (None, "a "),
        (Some([255, 0, 0]), "b"),
        (Some([255; 3]), "c"),
        (None, " & &1 d&é"),
    ];
    assert_eq!(parts, expected);
    assert!(client::color_codes("&35").is_empty());
}

#[test]
fn the_bind_wheel_is_read_and_changed() {
    let file = "add_bindwheel \"Kill\" \"kill\"\nadd_bindwheel a \"echo b\"\n";
    let mut c = client(&[("entity_bindwheel.cfg", file)]);
    let kill = client::WheelBind::new("Kill", "kill");
    assert_eq!(c.wheel, [kill, client::WheelBind::new("a", "echo b")]);
    c.run("remove_bindwheel Kill kill; bindwheel 2 c say d");
    let names: Vec<&str> = c.wheel.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["a", "", "c"]);
    c.run("bindwheel 9999 x y; bindwheel -1 x y; delete_all_bindwheel_binds");
    assert!(c.wheel.is_empty());
}

#[test]
fn the_bind_wheel_is_open_while_its_key_is_held() {
    let mut c = client(&[]);
    c.run("bind q +bindwheel");
    c.key("q", true);
    assert!(c.shows_wheel());
    c.key("q", false);
    assert!(!c.shows_wheel());
}

#[test]
fn spectating_works_with_the_keys_of_ddnet() {
    let mut c = client(&[]);
    c.key("mouse3", true);
    assert!(c.shows_spectator());
    c.key("mouse3", false);
    assert!(!c.shows_spectator());
    c.key("equals", true);
    c.run("spectate -1; spectate 4");
    let expected = [
        Action::SpectateNext { back: false },
        Action::Spectate(-1),
        Action::Spectate(4),
    ];
    assert_eq!(c.take_actions(), expected);
}

#[test]
fn parts_of_the_hud_can_be_moved() {
    let mut c = client(&[]);
    c.run("hud_scale movement_info 0.9; hud_move movement_info 0 19; hud_scale score 1000");
    let place = c.hud("movement_info");
    assert_eq!((place.scale, place.offset), (0.9, [0.0, 19.0]));
    assert_eq!(c.hud("score").scale, 5.0);
    assert_eq!(c.hud("player_state"), client::HudPlace::default());
}

#[test]
fn a_pause_changes_nothing_and_never_shoots() {
    let here = [Some(physics::vec2(0.0, 0.0)); 2];
    for shots in 0..5 {
        for is_held in [false, true] {
            let mut client = client(&[]);
            for _ in 0..shots {
                client.key("mouse1", true);
                client.key("mouse1", false);
            }
            if is_held {
                client.key("mouse1", true);
            }
            client.key("d", true);
            client.set_aim([-50.0, 20.0]);
            let before = client.tick(here, true)[0];
            let controls = client.pause();
            let still = controls.still()[0];
            client.resume(controls);
            let after = client.tick(here, true)[0];

            assert_eq!(client.aim(), [-50.0, 20.0]);
            assert_eq!(still, after);
            assert_eq!([after.direction, after.target[0]], [0, -50]);
            // Letting go is one step to an even number, which does not shoot.
            assert_eq!(after.fire, before.fire + is_held as u8);
            assert_eq!(after.fire % 2, 0);
        }
    }
}

#[test]
fn there_is_nothing_to_switch_to_without_a_dummy() {
    let mut c = client(&[]);
    c.tick([None; 2], false);
    c.set_aim([50.0, 60.0]);
    c.run("toggle cl_dummy 0 1");
    // Not even until the next tick
    assert_eq!((c.active(), c.aim()), (0, [50.0, 60.0]));
    c.tick([None; 2], false);
    assert_eq!(c.variables.number("cl_dummy"), 0);
}

//! Which keys do what. Everything that has a key is in the table below, and can be changed under
//! Settings > More settings.

use eframe::egui::{Event, InputState, Key, Modifiers};

/// A key together with the modifiers that are held
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    pub fn new(key: Key, modifiers: Modifiers) -> Self {
        Self {
            ctrl: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
            key,
        }
    }

    /// Reads text like `Ctrl+Shift+S`.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.rsplit('+');
        let mut chord = Self::new(Key::from_name(parts.next()?)?, Modifiers::NONE);
        for part in parts {
            match part {
                "Ctrl" => chord.ctrl = true,
                "Shift" => chord.shift = true,
                "Alt" => chord.alt = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    fn with_key(self, key: &str) -> String {
        let mut text = String::new();
        for (held, name) in [
            (self.ctrl, "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if held {
                text += name;
            }
        }
        text + key
    }

    /// How it is saved
    fn write(self) -> String {
        self.with_key(self.key.name())
    }

    /// How it is shown
    pub fn text(self) -> String {
        self.with_key(match self.key {
            Key::Plus => "+",
            Key::Minus => "-",
            Key::Equals => "=",
            key => key.name(),
        })
    }

    /// Whether pressing it in a text field would write something
    pub fn writes_text(self) -> bool {
        !self.ctrl && !self.alt && (self.key.name().len() == 1 || self.key == Key::Space)
    }

    /// Whether it was pressed in this frame, with exactly these modifiers
    fn pressed(self, i: &InputState) -> bool {
        let held = Self::new(self.key, i.modifiers) == self;
        // Windows are told to copy, to cut and to paste instead of getting these keys.
        let replaced = |key, event: fn(&Event) -> bool| {
            self.ctrl && self.key == key && i.events.iter().any(event)
        };
        held && (i.key_pressed(self.key)
            || replaced(Key::C, |e| matches!(e, Event::Copy))
            || replaced(Key::X, |e| matches!(e, Event::Cut))
            || replaced(Key::V, |e| matches!(e, Event::Paste(_))))
    }
}

pub struct Info {
    pub bind: Bind,
    /// How it is called in the settings file and in tooltips
    id: &'static str,
    pub section: &'static str,
    pub label: &'static str,
    /// Up to two, with a space between them
    defaults: &'static str,
}

macro_rules! binds {
    ($($section:literal { $($bind:ident $id:ident $label:literal $defaults:literal)* })*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Bind { $($($bind,)*)* }

        pub const BINDS: &[Info] = &[$($(Info {
            bind: Bind::$bind,
            id: stringify!($id),
            section: $section,
            label: $label,
            defaults: $defaults,
        },)*)*];
    };
}

binds! {
    "Files" {
        NewMap new_map "New map" "Ctrl+N"
        Open open "Open" "Ctrl+O Ctrl+L"
        Append append "Append" "Ctrl+A"
        Save save "Save" "Ctrl+S"
        SaveAs save_as "Save as" "Ctrl+Shift+S"
        SaveCopy save_copy "Save copy" "Ctrl+Shift+Alt+S"
        CloseMap close_map "Close map" "Ctrl+F4"
        NextMap next_map "Next map" "Ctrl+Tab"
        PreviousMap previous_map "Previous map" "Ctrl+Shift+Tab"
    }
    "Editing" {
        Undo undo "Undo" "Ctrl+Z"
        Redo redo "Redo" "Ctrl+Y Ctrl+Shift+Z"
        Prompt prompt "Find an action" "Ctrl+P"
        Search search "Search in list" "Ctrl+F"
        Chat chat "Coop chat" "Enter"
        Console console "DDNet console" "Shift+F1"
        LayerUp layer_up "Previous in list" "Up"
        LayerDown layer_down "Next in list" "Down"
        ExtendUp extend_up "Also select layer above" "Shift+Up"
        ExtendDown extend_down "Also select layer below" "Shift+Down"
        ModeLeft mode_left "Previous list" "Left"
        ModeRight mode_right "Next list" "Right"
        Pipette pipette "Color pipette" "Ctrl+Shift+C"
        Help help "Help" "F1"
    }
    "View" {
        MoveUp move_up "Move up" "W"
        MoveLeft move_left "Move left" "A"
        MoveDown move_down "Move down" "S"
        MoveRight move_right "Move right" "D"
        ZoomIn zoom_in "Zoom in" "Plus Equals"
        ZoomOut zoom_out "Zoom out" "Minus"
        Refocus refocus "Refocus" "Home"
        Grid grid "Grid" "Ctrl+G"
        HighDetail high_detail "High detail" "Ctrl+H"
        Animate animate "Animate" "Ctrl+M"
        TileInfo tile_info "Tile information" "Ctrl+I"
        TileInfoHex tile_info_hex "Tile information in hex" "Ctrl+Shift+I"
        PhysicsLayers physics_layers "Show physics layers" "Shift+G"
        OnlyPhysics only_physics "Only physics layers" ""
        SoundLayers sound_layers "Show sound layers" ""
        Interface interface "Show interface" "Tab"
        Play play "Test the map" "F5 Ctrl+Shift+E"
        Entities entities "Entities while testing" "PageUp"
        Fullscreen fullscreen "Fullscreen" "F11"
        DebugInfo debug_info "Show FPS" "Ctrl+Shift+D"
    }
    "Testing the map" {
        TeleportToCursor teleport_to_cursor "Teleport to cursor" ""
        TeleportDummy teleport_dummy "Teleport dummy to cursor" ""
        FreeView free_view "Toggle free view" ""
        Hitboxes hitboxes "Toggle pickup hitboxes" ""
        Rescue rescue "Back to last safe place" ""
        Respawn respawn "Respawn" ""
        ConnectDummy connect_dummy "Toggle dummy" ""
        Invincible invincible "Toggle invincible" ""
        EndlessHook endless_hook "Toggle endless hook" ""
        EndlessJump endless_jump "Toggle endless jumps" ""
        ToggleWeapons toggle_weapons "Toggle weapons" ""
        Unfreeze unfreeze "Unfreeze" ""
        Solo solo "Toggle solo" ""
    }
    "Brush" {
        ToolBrush tool_brush "Brush" "B"
        ToolLine tool_line "Line" "L"
        ToolRectangle tool_rectangle "Rectangle, again: outline" "U"
        ToolEllipse tool_ellipse "Ellipse, again: outline" "O"
        ToolFreehand tool_freehand "Freehand" "F"
        ToolBucket tool_bucket "Bucket" "G"
        PickTiles pick_tiles "Pick tiles or show quad image (hold)" "Space"
        PinPicker pin_picker "Keep tile picker open" "Ctrl+Space"
        FlipX flip_x "Flip horizontally" "N"
        FlipY flip_y "Flip vertically" "M"
        RotateLeft rotate_left "Rotate counter-clockwise" "R"
        RotateRight rotate_right "Rotate clockwise" "T"
        Destructive destructive "Destructive" "Ctrl+D"
        Unused unused "Allow unused tiles" "Ctrl+U"
        Values values "Tile values or text mode" "Ctrl+T"
        FreeNumbers free_numbers "Find free tile number" "Ctrl+F"
    }
    "Quads, sounds and envelopes" {
        AddQuad add_quad "Add quad or sound source" "Ctrl+Q"
        RotateQuads rotate_quads "Rotate selected quads" "R"
        ScaleQuads scale_quads "Scale selected quads" "E"
        Record record "Record movement" "Ctrl+R"
        PlaySound play_sound "Play or pause sound" "Space"
        ScalePoints scale_points "Scale envelope points" "S"
        CopyPoints copy_points "Copy envelope points" "Ctrl+C"
        PastePoints paste_points "Insert envelope points" "Ctrl+V"
        DeletePoints delete_points "Delete envelope points" "Delete"
    }
    "Stored brushes" {
        Store1 store_1 "Store brush 1" "Ctrl+1"
        Store2 store_2 "Store brush 2" "Ctrl+2"
        Store3 store_3 "Store brush 3" "Ctrl+3"
        Store4 store_4 "Store brush 4" "Ctrl+4"
        Store5 store_5 "Store brush 5" "Ctrl+5"
        Store6 store_6 "Store brush 6" "Ctrl+6"
        Store7 store_7 "Store brush 7" "Ctrl+7"
        Store8 store_8 "Store brush 8" "Ctrl+8"
        Store9 store_9 "Store brush 9" "Ctrl+9"
        Store10 store_10 "Store brush 10" "Ctrl+0"
        Recall1 recall_1 "Use brush 1" "1"
        Recall2 recall_2 "Use brush 2" "2"
        Recall3 recall_3 "Use brush 3" "3"
        Recall4 recall_4 "Use brush 4" "4"
        Recall5 recall_5 "Use brush 5" "5"
        Recall6 recall_6 "Use brush 6" "6"
        Recall7 recall_7 "Use brush 7" "7"
        Recall8 recall_8 "Use brush 8" "8"
        Recall9 recall_9 "Use brush 9" "9"
        Recall10 recall_10 "Use brush 10" "0"
    }
}

/// These work while testing, where most others do not.
pub const TESTING: &str = "Testing the map";
/// Work everywhere
const ALWAYS: [Bind; 4] = [
    Bind::Play,
    Bind::Fullscreen,
    Bind::DebugInfo,
    Bind::Entities,
];

/// These can have the same key, as it depends on the selected layer or the mouse which one is meant.
const TOGETHER: [[Bind; 2]; 4] = [
    [Bind::Search, Bind::FreeNumbers],
    [Bind::RotateLeft, Bind::RotateQuads],
    [Bind::PickTiles, Bind::PlaySound],
    [Bind::MoveDown, Bind::ScalePoints],
];

/// Each action can have two keys.
pub type Slots = [Option<Chord>; 2];

#[derive(Clone, Debug, PartialEq)]
pub struct Keybinds([Slots; BINDS.len()]);

impl Default for Keybinds {
    fn default() -> Self {
        Self(std::array::from_fn(|i| parse_slots(BINDS[i].defaults)))
    }
}

fn parse_slots(text: &str) -> Slots {
    let mut words = text.split_whitespace();
    [(); 2].map(|_| words.next().and_then(Chord::parse))
}

impl Keybinds {
    pub fn get(&self, bind: Bind) -> Slots {
        self.0[bind as usize]
    }

    pub fn set(&mut self, bind: Bind, slot: usize, chord: Option<Chord>) {
        let slots = &mut self.0[bind as usize];
        slots[slot] = chord;
        if slots[0] == slots[1] {
            slots[1] = None;
        }
    }

    pub fn is_default(&self, bind: Bind) -> bool {
        self.get(bind) == parse_slots(BINDS[bind as usize].defaults)
    }

    pub fn reset(&mut self, bind: Bind) {
        self.0[bind as usize] = parse_slots(BINDS[bind as usize].defaults);
    }

    /// Other actions that the same key would also run
    pub fn conflicts(&self, bind: Bind, chord: Chord) -> impl Iterator<Item = &'static Info> {
        BINDS.iter().filter(move |other| {
            let is_apart = |a: &Info, b: &Info| {
                a.section == TESTING && b.section != TESTING && !ALWAYS.contains(&b.bind)
            };
            let own = &BINDS[bind as usize];
            if is_apart(own, other) || is_apart(other, own) {
                return false;
            }
            let together = |pair: &[Bind; 2]| pair.contains(&bind) && pair.contains(&other.bind);
            other.bind != bind
                && self.get(other.bind).contains(&Some(chord))
                && !TOGETHER.iter().any(together)
        })
    }

    pub fn pressed(&self, i: &InputState, bind: Bind) -> bool {
        self.get(bind).iter().flatten().any(|c| c.pressed(i))
    }

    /// The same, but also with other modifiers than Ctrl, which change what the key does. Keys
    /// that mean something else with these modifiers are left out.
    pub fn pressed_with_any(&self, i: &InputState, bind: Bind) -> bool {
        let fits = |chord: &Chord| {
            let held = Chord::new(chord.key, i.modifiers);
            let more = Chord {
                shift: chord.shift || held.shift,
                alt: chord.alt || held.alt,
                ..*chord
            };
            held.pressed(i)
                && held == more
                && (held == *chord || !self.0.iter().flatten().any(|c| *c == Some(held)))
        };
        self.get(bind).iter().flatten().any(fits)
    }

    /// The same for testing, where Ctrl, Shift and Alt are often held for something else, such as
    /// the hook. Only keys that also work there can be meant instead.
    pub fn pressed_in_test(&self, i: &InputState, bind: Bind) -> bool {
        let works = |info: &Info| info.section == TESTING || ALWAYS.contains(&info.bind);
        let fits = |chord: &Chord| {
            let held = Chord::new(chord.key, i.modifiers);
            let includes = |a: Chord, b: Chord| {
                a.key == b.key && (a.ctrl || !b.ctrl) && (a.shift || !b.shift) && (a.alt || !b.alt)
            };
            // One with more modifiers that are held is what was meant.
            let mut all = BINDS.iter().filter(|b| works(b));
            let is_closer = |c: &Chord| c != chord && includes(*c, *chord) && includes(held, *c);
            held.pressed(i)
                && includes(held, *chord)
                && !all.any(|b| self.get(b.bind).iter().flatten().any(is_closer))
        };
        self.get(bind).iter().flatten().any(fits)
    }

    /// Whether it is held down
    pub fn down(&self, i: &InputState, bind: Bind) -> bool {
        self.get(bind).iter().flatten().any(|c| {
            let m = i.modifiers;
            i.key_down(c.key)
                && (m.command || !c.ctrl)
                && (m.shift || !c.shift)
                && (m.alt || !c.alt)
        })
    }

    /// The first key, or nothing
    pub fn text(&self, bind: Bind) -> String {
        let mut chords = self.get(bind).into_iter().flatten();
        chords.next().map_or(String::new(), Chord::text)
    }

    /// Fills in the keys at the start of a tooltip, such as `[{save}] Save the map.`
    pub fn fill(&self, text: &str) -> String {
        let Some((keys, rest)) = text.strip_prefix('[').and_then(|t| t.split_once("] ")) else {
            return text.to_owned();
        };
        let fill = |part: &str| {
            let Some((before, id)) = part.split_once('{') else {
                return Some(part.to_owned());
            };
            let info = BINDS.iter().find(|b| Some(b.id) == id.strip_suffix('}'))?;
            let key = self.text(info.bind);
            (!key.is_empty()).then(|| format!("{before}{key}"))
        };
        let keys: Vec<_> = keys.split(", ").filter_map(fill).collect();
        match keys.is_empty() {
            true => rest.to_owned(),
            false => format!("[{}] {rest}", keys.join(", ")),
        }
    }

    /// Reads what [`Self::write`] has written. Unknown names and keys are skipped.
    pub fn read(&mut self, text: &str) {
        let (id, keys) = text.split_once(' ').unwrap_or((text, ""));
        // How it was called before
        let id = if id == "give_weapons" {
            "toggle_weapons"
        } else {
            id
        };
        if let Some(info) = BINDS.iter().find(|b| b.id == id) {
            self.0[info.bind as usize] = parse_slots(keys);
        }
    }

    /// Those that were changed, so that the others follow new versions of the editor
    pub fn write(&self) -> impl Iterator<Item = String> {
        let changed = BINDS.iter().filter(|b| !self.is_default(b.bind));
        changed.map(|info| {
            let keys = self
                .get(info.bind)
                .map(|c| c.map_or("none".into(), Chord::write));
            format!("{} {}", info.id, keys.join(" "))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(key: Key, modifiers: Modifiers) -> InputState {
        let event = Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut input = InputState::default();
        input.events.push(event);
        input.modifiers = modifiers;
        input.keys_down.insert(key);
        input
    }

    #[test]
    fn the_defaults_are_valid_and_unique() {
        let binds = Keybinds::default();
        for (i, info) in BINDS.iter().enumerate() {
            assert_eq!(info.bind as usize, i);
            let count = binds.get(info.bind).iter().flatten().count();
            assert_eq!(
                count,
                info.defaults.split_whitespace().count(),
                "{}",
                info.id
            );
            assert_eq!(BINDS.iter().filter(|b| b.id == info.id).count(), 1);
            for chord in binds.get(info.bind).into_iter().flatten() {
                assert_eq!(binds.conflicts(info.bind, chord).count(), 0, "{}", info.id);
            }
        }
        assert_eq!(binds.write().count(), 0);
    }

    #[test]
    fn every_key_can_be_saved() {
        for key in Key::ALL {
            for modifiers in [Modifiers::NONE, Modifiers::COMMAND | Modifiers::ALT] {
                let chord = Chord::new(*key, modifiers);
                assert_eq!(Chord::parse(&chord.write()), Some(chord));
            }
        }
        for text in ["", "Ctrl+", "Hyper+A", "none", "Nonsense"] {
            assert_eq!(Chord::parse(text), None, "{text}");
        }
    }

    #[test]
    fn changes_are_read_back() {
        let mut binds = Keybinds::default();
        binds.set(Bind::Save, 0, Chord::parse("F5"));
        binds.set(Bind::Redo, 0, None);
        binds.set(Bind::Help, 0, None);
        let lines: Vec<_> = binds.write().collect();
        assert_eq!(lines.len(), 3);
        let mut read = Keybinds::default();
        lines.iter().for_each(|l| read.read(l));
        assert_eq!(read, binds);
        read.read("future F7");
        assert_eq!(read, binds);
        for bind in [Bind::Save, Bind::Redo, Bind::Help] {
            read.reset(bind);
        }
        assert_eq!(read, Keybinds::default());
    }

    #[test]
    fn the_same_key_twice_is_a_conflict() {
        let mut binds = Keybinds::default();
        let undo = Chord::parse("Ctrl+Z").unwrap();
        binds.set(Bind::Save, 1, Some(undo));
        let names = |bind| {
            binds
                .conflicts(bind, undo)
                .map(|i| i.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Bind::Save), ["undo"]);
        assert_eq!(names(Bind::Undo), ["save"]);
    }

    #[test]
    fn modifiers_have_to_fit() {
        let mut binds = Keybinds::default();
        let (ctrl, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        let save = input(Key::S, ctrl);
        assert!(binds.pressed(&save, Bind::Save) && !binds.pressed(&save, Bind::SaveAs));
        assert!(!binds.pressed_with_any(&save, Bind::MoveDown));
        let fast = input(Key::S, shift);
        assert!(!binds.pressed(&fast, Bind::MoveDown));
        assert!(binds.pressed_with_any(&fast, Bind::MoveDown));
        // With a meaning of its own, the key does not move the view any more.
        binds.set(Bind::Help, 0, Chord::parse("Shift+S"));
        assert!(!binds.pressed_with_any(&fast, Bind::MoveDown));
        assert!(binds.down(&input(Key::Space, ctrl), Bind::PickTiles));

        let mut copy = InputState::default();
        copy.events.push(Event::Copy);
        copy.modifiers = ctrl | shift;
        assert!(binds.pressed(&copy, Bind::Pipette));
    }

    #[test]
    fn keys_for_testing_work_with_other_modifiers() {
        let mut binds = Keybinds::default();
        let (ctrl, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        let tele = Bind::TeleportToCursor;
        binds.set(tele, 0, Chord::parse("Z"));
        // Ctrl+Z is only taken in the editor.
        for modifiers in [Modifiers::NONE, ctrl, shift, ctrl | shift | Modifiers::ALT] {
            assert!(binds.pressed_in_test(&input(Key::Z, modifiers), tele));
        }
        assert!(!binds.pressed(&input(Key::Z, ctrl), tele));
        binds.set(Bind::Rescue, 0, Chord::parse("Ctrl+Z"));
        assert!(!binds.pressed_in_test(&input(Key::Z, ctrl), tele));
        for (modifiers, works) in [(Modifiers::NONE, false), (ctrl, true), (ctrl | shift, true)] {
            assert_eq!(
                binds.pressed_in_test(&input(Key::Z, modifiers), Bind::Rescue),
                works
            );
        }
        // This one leaves the test.
        binds.set(tele, 0, Chord::parse("E"));
        assert!(!binds.pressed_in_test(&input(Key::E, ctrl | shift), tele));
        assert!(binds.pressed_in_test(&input(Key::E, ctrl), tele));
        binds.set(tele, 0, Chord::parse("V"));
        let mut paste = InputState::default();
        paste.events.push(Event::Paste("text".into()));
        paste.modifiers = ctrl;
        assert!(binds.pressed_in_test(&paste, tele));
    }

    #[test]
    fn tooltips_show_the_current_keys() {
        let mut binds = Keybinds::default();
        assert_eq!(binds.fill("[{save}] Save."), "[Ctrl+S] Save.");
        assert_eq!(binds.fill("Save [x] {save}"), "Save [x] {save}");
        let picker = "[{pin_picker}, Hold {pick_tiles}] Pick.";
        assert_eq!(binds.fill(picker), "[Ctrl+Space, Hold Space] Pick.");
        binds.set(Bind::PinPicker, 0, None);
        assert_eq!(binds.fill(picker), "[Hold Space] Pick.");
        binds.set(Bind::PickTiles, 0, None);
        assert_eq!(binds.fill(picker), "Pick.");
    }

    #[test]
    fn tooltips_only_name_keys_that_exist() {
        let sources = [
            include_str!("panels.rs"),
            include_str!("draw_tools.rs"),
            include_str!("more_settings.rs"),
            include_str!("prompt.rs"),
            include_str!("list_search.rs"),
            include_str!("numbers.rs"),
            include_str!("pipette.rs"),
            include_str!("sounds.rs"),
            include_str!("entities.rs"),
        ];
        let mut count = 0;
        for start in sources.iter().flat_map(|s| s.split("\"[").skip(1)) {
            let Some((keys, _)) = start.split_once("] ").filter(|(k, _)| k.contains('{')) else {
                continue;
            };
            for id in keys.split('{').skip(1) {
                let id = id.split('}').next().unwrap();
                assert!(BINDS.iter().any(|b| b.id == id), "{id}");
                count += 1;
            }
        }
        assert!(count > 40, "{count}");
    }
}

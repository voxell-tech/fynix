//! Typing into a text field with the keys, through Bevy's own text
//! input.

use bevy::app::App;
use bevy::asset::{AssetId, Assets};
use bevy::ecs::entity::Entity;
use bevy::ecs::resource::Resource;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input_focus::{InputDispatchPlugin, InputFocusPlugin};
use bevy::text::{
    EditableText, Font, TextEdit, TextPlugin, TextReadWriteMode,
};
use bevy::ui_widgets::TextInputPlugin;
use bevy::window::{Ime, PrimaryWindow, Window};
use lenz::Lenz;

use super::layout::laid_out;
use super::{Plain, children};
use crate::accessibility::{Action, ActionData, Refused, perform};
use crate::views::text_field;
use crate::{bind_resource, mount};

const INTER: &[u8] =
    include_bytes!("../../../../assets/fonts/Inter.ttf");

#[derive(Resource, Lenz, Default)]
struct Torch {
    name: String,
}

/// A text field with the focus, and the keyboard that types into it.
struct Typed {
    app: App,
    window: Entity,
    input: Entity,
}

impl Typed {
    /// A field holding `text`, with the caret at its end.
    fn new(text: &str) -> Self {
        let mut app = laid_out();
        app.add_plugins((
            TextPlugin,
            InputFocusPlugin,
            InputDispatchPlugin,
            TextInputPlugin,
        ))
        .add_message::<Ime>()
        .insert_resource(Torch { name: text.into() });
        app.world_mut()
            .resource_mut::<Assets<Font>>()
            .insert(
                AssetId::default(),
                Font::from_bytes(INTER.to_vec()),
            )
            .unwrap();
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        let field = mount::<Plain>(
            app.world_mut(),
            text_field(bind_resource(Torch::cursor().name())),
        );
        let input = children(&app, field)[0];
        app.update();
        perform(app.world_mut(), input, Action::Focus, None).unwrap();
        app.world_mut()
            .get_mut::<EditableText>(input)
            .unwrap()
            .queue_edit(TextEdit::TextEnd(false));
        let mut typed = Self { app, window, input };
        typed.wait(3);
        typed
    }

    fn wait(&mut self, frames: usize) {
        (0..frames).for_each(|_| self.app.update());
    }

    /// Sends a key without running a frame.
    fn send(&mut self, code: KeyCode, key: Key, state: ButtonState) {
        let text = match &key {
            Key::Character(typed) => Some(typed.clone()),
            _ => None,
        };
        self.app.world_mut().write_message(KeyboardInput {
            key_code: code,
            logical_key: key,
            state,
            text,
            repeat: false,
            window: self.window,
        });
    }

    fn down(&mut self, code: KeyCode, key: Key) {
        self.send(code, key, ButtonState::Pressed);
    }

    /// Types each of `parts` in a frame of its own.
    fn write<'a>(
        &mut self,
        parts: impl IntoIterator<Item = &'a str>,
    ) {
        for part in parts {
            self.down(KeyCode::KeyA, Key::Character(part.into()));
            self.wait(2);
        }
    }

    fn command(&mut self, state: ButtonState) {
        let (code, key) = if cfg!(target_os = "macos") {
            (KeyCode::SuperLeft, Key::Super)
        } else {
            (KeyCode::ControlLeft, Key::Control)
        };
        self.send(code, key, state);
    }

    fn undo(&mut self) {
        self.command(ButtonState::Pressed);
        self.down(KeyCode::KeyZ, Key::Character("z".into()));
        self.wait(1);
        self.command(ButtonState::Released);
        self.wait(1);
    }

    fn shown(&self) -> String {
        let field = self.app.world().get::<EditableText>(self.input);
        field.unwrap().value().to_string()
    }
}

#[test]
fn an_undo_key_leaves_a_read_only_text() {
    let mut typed = Typed::new("ab");
    typed.write(["c"]);
    typed
        .app
        .world_mut()
        .entity_mut(typed.input)
        .insert(TextReadWriteMode::ReadOnly);
    typed.undo();
    assert_eq!(typed.shown(), "abc");

    let request = |typed: &mut Typed| {
        let text = Some(ActionData::Value("oak".into()));
        let world = typed.app.world_mut();
        perform(world, typed.input, Action::SetValue, text)
    };
    assert!(matches!(
        request(&mut typed),
        Err(Refused::Failed { why, .. }) if why == "it is read-only"
    ));
    typed
        .app
        .world_mut()
        .entity_mut(typed.input)
        .insert(TextReadWriteMode::Editable);
    typed.undo();
    assert_eq!(typed.shown(), "ab");
    assert_eq!(request(&mut typed), Ok(()));
    assert_eq!(typed.shown(), "oak");
}

#[test]
fn a_key_applies_the_edits_of_its_frame_first() {
    // What is pasted, and the key after it, in one slow frame.
    let paste = |typed: &mut Typed| {
        typed
            .app
            .world_mut()
            .get_mut::<EditableText>(typed.input)
            .unwrap()
            .queue_edit(TextEdit::Insert("pasted".into()));
    };
    let mut typed = Typed::new("");
    typed.write(["o", "a", "k"]);
    paste(&mut typed);
    typed.undo();
    assert_eq!(typed.shown(), "oak");
    typed.undo();
    assert_eq!(typed.shown(), "");

    paste(&mut typed);
    typed.down(KeyCode::Escape, Key::Escape);
    typed.wait(2);
    assert_eq!(typed.shown(), "");

    let mut typed = Typed::new("ab");
    paste(&mut typed);
    typed.down(KeyCode::Enter, Key::Enter);
    typed.wait(2);
    assert_eq!(typed.shown(), "abpasted");
    let torch = typed.app.world().resource::<Torch>();
    assert_eq!(torch.name, "abpasted");
}

#[test]
fn a_held_erase_key_is_one_step() {
    let mut typed = Typed::new("oak tree");
    let erase = |typed: &mut Typed, times: usize| {
        for _ in 0..times {
            typed.down(KeyCode::Backspace, Key::Backspace);
            typed.wait(1);
        }
    };
    typed.write(["s"]);
    erase(&mut typed, 6);
    assert_eq!(typed.shown(), "oak");
    // The caret moves, and moves again in the frame of a key.
    typed.down(KeyCode::ArrowLeft, Key::ArrowLeft);
    erase(&mut typed, 1);
    typed.down(KeyCode::Home, Key::Home);
    typed.down(KeyCode::Delete, Key::Delete);
    typed.wait(2);
    assert_eq!(typed.shown(), "k");
    // A selection erased is a step, and so is a letter.
    typed.write(["a"]);
    typed.down(KeyCode::ArrowLeft, Key::ArrowLeft);
    typed.wait(1);
    typed.command(ButtonState::Pressed);
    typed.down(KeyCode::KeyA, Key::Character("a".into()));
    typed.wait(1);
    typed.command(ButtonState::Released);
    erase(&mut typed, 1);
    assert_eq!(typed.shown(), "");
    for left in ["ak", "k", "ok", "oak", "oak trees", "oak tree"] {
        typed.undo();
        assert_eq!(typed.shown(), left);
    }
}

#[test]
fn what_an_input_method_commits_is_one_step() {
    let mut typed = Typed::new("ab");
    let window = typed.window;
    let preedit = |typed: &mut Typed, value: &str| {
        typed.app.world_mut().write_message(Ime::Preedit {
            window,
            value: value.into(),
            cursor: Some((value.len(), value.len())),
        });
        typed.app.update();
    };
    for part in ["n", "ni", "nih", "niha", "nihao"] {
        preedit(&mut typed, part);
        assert_eq!(typed.shown(), "ab");
        typed.undo();
        assert_eq!(typed.shown(), "ab");
    }
    typed.app.world_mut().write_message(Ime::Commit {
        window,
        value: "\u{4f60}\u{597d}".into(),
    });
    preedit(&mut typed, "");
    typed.write(["x"]);
    assert_eq!(typed.shown(), "ab\u{4f60}\u{597d}x");
    for left in ["ab\u{4f60}\u{597d}", "ab"] {
        typed.undo();
        assert_eq!(typed.shown(), left);
    }
}

#[test]
fn a_letter_of_several_characters_is_undone_whole() {
    for parts in [
        // From right to left.
        &["\u{5e9}", "\u{5dc}", "\u{5d5}"][..],
        // One emoji of five characters.
        &["\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"],
        // A consonant and the signs joined to it.
        &["\u{915}", "\u{94d}", "\u{937}", "\u{93f}"],
    ] {
        let mut typed = Typed::new("");
        typed.write(parts.iter().copied());
        assert_eq!(typed.shown(), parts.concat());
        typed.undo();
        assert_eq!(typed.shown(), "");
    }
}

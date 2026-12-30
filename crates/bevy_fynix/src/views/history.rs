//! The undo history of a text field: what it held before each step
//! of editing, and what undone steps can be redone.

use core::time::Duration;

use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};

/// The most steps kept to undo.
const MOST: usize = 100;

/// How long typing or erasing may pause before the next change is a
/// new step.
const PAUSE: Duration = Duration::from_secs(1);

/// What a change did, which says whether it joins the step before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// One typed character, which begins a word when it is not a
    /// space after one.
    Typing { starts_word: bool },
    /// What is by the caret was erased, a character or a word.
    Erasing,
    /// Anything else, such as a paste, a cut or the erasing of a
    /// selection: its own step.
    Other,
}

/// Which way a key moves through the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Undo,
    Redo,
}

/// The states a field was in, oldest first, and the undone ones.
#[derive(Debug)]
pub(crate) struct History<S> {
    undo: Vec<S>,
    redo: Vec<S>,
    /// The kind of the last change and when it was, while the next
    /// of the same kind may join it.
    last: Option<(Change, Duration)>,
}

impl<S> Default for History<S> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
        }
    }
}

impl<S> History<S> {
    /// Notes that `before` is about to be changed by `change`, at
    /// `now`. The letters of a word join the step of the first, and
    /// so does erasing that goes on.
    pub fn record(
        &mut self,
        before: S,
        change: Change,
        now: Duration,
    ) {
        self.redo.clear();
        let joins = match (self.last, change) {
            (
                Some((Change::Typing { .. }, at)),
                Change::Typing { starts_word: false },
            )
            | (Some((Change::Erasing, at)), Change::Erasing) => {
                now.saturating_sub(at) < PAUSE
            }
            _ => false,
        };
        if joins {
            self.last = Some((change, now));
            return;
        }
        self.undo.push(before);
        if self.undo.len() > MOST {
            self.undo.remove(0);
        }
        self.last = match change {
            Change::Other => None,
            _ => Some((change, now)),
        };
    }

    /// The state before the last step, given the `current` one,
    /// which can then be redone.
    pub fn undo(&mut self, current: S) -> Option<S> {
        let before = self.undo.pop()?;
        self.redo.push(current);
        self.last = None;
        Some(before)
    }

    /// The state last undone, given the `current` one.
    pub fn redo(&mut self, current: S) -> Option<S> {
        let after = self.redo.pop()?;
        self.undo.push(current);
        self.last = None;
        Some(after)
    }

    /// Whether there is a step to go in the direction `way`.
    pub fn can_step(&self, way: Direction) -> bool {
        match way {
            Direction::Undo => !self.undo.is_empty(),
            Direction::Redo => !self.redo.is_empty(),
        }
    }

    /// Ends the run of typing or erasing, as when the caret moves, so
    /// the next change is a step of its own.
    pub fn break_run(&mut self) {
        self.last = None;
    }

    /// Forgets every step, as when the text is replaced from outside.
    pub fn reset(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.last = None;
    }
}

/// The change that `typed` made in a text that had `before` ahead of
/// it, when one character was added; `None` for the rest.
pub(crate) fn typing(before: &str, typed: &str) -> Option<Change> {
    let mut chars = typed.chars();
    let one = chars.next()?;
    if chars.next().is_some() || one == '\n' {
        return None;
    }
    let after_space =
        before.chars().next_back().is_none_or(char::is_whitespace);
    Some(Change::Typing {
        starts_word: !one.is_whitespace() && after_space,
    })
}

/// Whether `input` is `letter`, by what it types or, for other
/// scripts, by its place on the keyboard.
fn is_letter(
    input: &KeyboardInput,
    letter: &str,
    code: KeyCode,
) -> bool {
    match &input.logical_key {
        Key::Character(typed) if typed.is_ascii() => {
            typed.eq_ignore_ascii_case(letter)
        }
        Key::Character(_) => input.key_code == code,
        _ => false,
    }
}

/// The way `input` moves through the history. `command` says the
/// key of shortcuts is down, with no other modifier but shift,
/// which `shift` says.
pub(crate) fn direction(
    input: &KeyboardInput,
    command: bool,
    shift: bool,
    mac: bool,
) -> Option<Direction> {
    if !command || !input.state.is_pressed() {
        return None;
    }
    match (shift, is_letter(input, "z", KeyCode::KeyZ)) {
        (false, true) => Some(Direction::Undo),
        (true, true) => Some(Direction::Redo),
        _ if !mac
            && !shift
            && is_letter(input, "y", KeyCode::KeyY) =>
        {
            Some(Direction::Redo)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: fn(bool) -> Change =
        |starts_word| Change::Typing { starts_word };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Types each letter of `text` into a history of strings.
    fn typed(
        history: &mut History<String>,
        shown: &mut String,
        text: &str,
        at: &mut u64,
    ) {
        for letter in text.chars() {
            let one = letter.to_string();
            let change = typing(shown, &one).unwrap();
            history.record(shown.clone(), change, ms(*at));
            shown.push(letter);
            *at += 100;
        }
    }

    #[test]
    fn typing_joins_a_word_and_a_new_word_is_a_new_step() {
        let mut history = History::default();
        let (mut shown, mut at) = (String::new(), 0);
        typed(&mut history, &mut shown, "hi you", &mut at);
        assert_eq!(
            history.undo(shown.clone()).as_deref(),
            Some("hi ")
        );
        assert_eq!(history.undo("hi ".into()).as_deref(), Some(""));
        assert_eq!(history.undo(String::new()), None);
    }

    #[test]
    fn a_pause_breaks_typing_into_a_new_step() {
        let mut history = History::default();
        history.record("".to_string(), T(true), ms(0));
        history.record("a".to_string(), T(false), ms(500));
        history.record("ab".to_string(), T(false), ms(2000));
        assert_eq!(history.undo("abc".into()).as_deref(), Some("ab"));
        assert_eq!(history.undo("ab".into()).as_deref(), Some(""));
    }

    #[test]
    fn a_paste_is_its_own_step_and_ends_the_typing_before_it() {
        let mut history = History::default();
        history.record("".to_string(), T(true), ms(0));
        history.record("a".to_string(), Change::Other, ms(10));
        history.record("apasted".to_string(), T(false), ms(20));
        assert_eq!(
            history.undo("apastedb".into()).as_deref(),
            Some("apasted")
        );
        assert_eq!(
            history.undo("apasted".into()).as_deref(),
            Some("a")
        );
        assert_eq!(history.undo("a".into()).as_deref(), Some(""));
    }

    #[test]
    fn erasing_is_one_step_until_a_pause_or_another_change() {
        let mut history = History::default();
        history.record("abcd".to_string(), Change::Erasing, ms(0));
        history.record("abc".to_string(), Change::Erasing, ms(100));
        history.record("ab".to_string(), Change::Erasing, ms(200));
        // After a pause.
        history.record("a".to_string(), Change::Erasing, ms(2000));
        history.record("".to_string(), T(false), ms(2100));
        history.record("e".to_string(), Change::Erasing, ms(2200));
        for before in ["e", "", "a", "abcd"] {
            let undone = history.undo(String::new());
            assert_eq!(undone.as_deref(), Some(before));
        }
    }

    #[test]
    fn moving_the_caret_ends_a_run_of_typing() {
        let mut history = History::default();
        history.record("".to_string(), T(true), ms(0));
        history.record("a".to_string(), T(false), ms(100));
        history.break_run();
        history.record("ab".to_string(), T(false), ms(200));
        assert_eq!(history.undo("abc".into()).as_deref(), Some("ab"));
        assert_eq!(history.undo("ab".into()).as_deref(), Some(""));
    }

    #[test]
    fn redo_brings_back_what_undo_took_and_a_new_edit_clears_it() {
        let mut history = History::default();
        history.record("a".to_string(), Change::Other, ms(0));
        history.record("ab".to_string(), Change::Other, ms(1));
        assert_eq!(history.undo("abc".into()).as_deref(), Some("ab"));
        assert_eq!(history.undo("ab".into()).as_deref(), Some("a"));
        assert_eq!(history.redo("a".into()).as_deref(), Some("ab"));
        assert_eq!(history.redo("ab".into()).as_deref(), Some("abc"));
        assert_eq!(history.redo("abc".into()), None);
        assert_eq!(history.undo("abc".into()).as_deref(), Some("ab"));
        // A new edit after an undo drops what was undone.
        history.record("ab".to_string(), Change::Other, ms(2));
        assert_eq!(history.redo("abd".into()), None);
    }

    #[test]
    fn only_the_latest_steps_are_kept_and_reset_forgets_all() {
        let mut history = History::default();
        for n in 0..(MOST + 20) {
            history.record(n, Change::Other, ms(0));
        }
        let mut steps = 0;
        while history.undo(0).is_some() {
            steps += 1;
        }
        assert_eq!(steps, MOST);
        history.record(1, Change::Other, ms(0));
        history.reset();
        assert_eq!(history.undo(2), None);
        assert_eq!(history.redo(2), None);
    }

    #[test]
    fn a_character_begins_a_word_after_a_space_or_at_the_start() {
        assert_eq!(typing("", "a"), Some(T(true)));
        assert_eq!(typing("a ", "b"), Some(T(true)));
        assert_eq!(typing("a", "b"), Some(T(false)));
        assert_eq!(typing("a", " "), Some(T(false)));
        assert_eq!(typing("a", "\n"), None);
        assert_eq!(typing("a", "bc"), None);
    }
}

//! The tree as text, for whoever reads rather than sees.

use core::fmt::{self, Write as _};
use core::iter;
use std::collections::HashMap;

use accesskit::{Role, Toggled};

use super::Accessible;

/// `tree` as an indented list, one line for each control, group or
/// text, in the form Playwright writes a page's accessibility tree:
///
/// ```text
/// - tablist:
///   - tab "Scene" [selected] [ref=31v0]
/// - textbox "Search" [ref=40v0]: rock
/// - group "Position":
///   - spinbutton "x" [ref=52v0]: 1.5
///   - checkbox "Locked" [checked] [ref=57v0]
/// - text: 3 agents are working
/// ```
///
/// A `ref` names a control to a [`Locator`](super::Locator) for as
/// long as it is there.
pub fn outline(tree: &[Accessible]) -> String {
    let mut text = String::new();
    for part in tree {
        write(part, 0, &mut text);
    }
    text
}

fn write(part: &Accessible, depth: usize, text: &mut String) {
    let indent = "  ".repeat(depth);
    if part.is_text() {
        let _ = writeln!(
            text,
            "{indent}- text: {}",
            one_line(&part.name)
        );
        return;
    }
    let _ = write!(text, "{indent}- {part}");
    // What contains only texts is written with them on its line.
    let is_leaf = part.children.iter().all(Accessible::is_text);
    let value = part.value.as_deref().filter(|v| !v.is_empty());
    if is_leaf {
        let texts = value
            .into_iter()
            .chain(part.children.iter().map(|c| c.name.as_str()))
            .map(one_line)
            .collect::<Vec<_>>();
        if !texts.is_empty() {
            let _ = write!(text, ": {}", texts.join(" "));
        }
        text.push('\n');
        return;
    }
    match value {
        Some(value) => {
            let _ = writeln!(text, ": {}", one_line(value));
        }
        None => text.push_str(":\n"),
    }
    for child in &part.children {
        write(child, depth + 1, text);
    }
}

fn one_line(text: &str) -> String {
    text.replace('\n', "\\n")
}

/// `name` in quotes and on one line, as [`unquoted`] reads it.
pub(super) fn quoted(name: &str) -> String {
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", one_line(&escaped))
}

/// The name a [`quoted`] one says, read from after its first quote,
/// and the text after its last. `None` when it has no last quote.
pub(super) fn unquoted(text: &str) -> Option<(String, &str)> {
    let mut name = String::new();
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((name, &text[at + 1..])),
            '\\' => match chars.next()?.1 {
                'n' => name.push('\n'),
                c @ ('"' | '\\') => name.push(c),
                c => name.extend(['\\', c]),
            },
            c => name.push(c),
        }
    }
    None
}

/// Its line without what it is set to: its role, name, states and
/// ref.
impl fmt::Display for Accessible {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(role_name(self.role))?;
        if !self.name.is_empty() {
            write!(f, " {}", quoted(&self.name))?;
        }
        match self.toggled {
            Some(Toggled::True) if self.role == Role::Button => {
                f.write_str(" [pressed]")?;
            }
            Some(Toggled::True) => f.write_str(" [checked]")?,
            Some(Toggled::Mixed) => f.write_str(" [mixed]")?,
            _ => {}
        }
        if self.selected == Some(true) {
            f.write_str(" [selected]")?;
        }
        if let Some(level) = self.level {
            write!(f, " [level={level}]")?;
        }
        match self.expanded {
            Some(true) => f.write_str(" [expanded]")?,
            Some(false) => f.write_str(" [collapsed]")?,
            None => {}
        }
        if self.is_disabled {
            f.write_str(" [disabled]")?;
        }
        if self.is_focused {
            f.write_str(" [focused]")?;
        }
        if !self.is_in_view {
            f.write_str(" [scrolled out]")?;
        }
        if let Some(shortcut) = &self.shortcut {
            write!(f, " [shortcut={shortcut}]")?;
        }
        if let Some(description) = &self.description {
            write!(f, " [description={description:?}]")?;
        }
        if self.is_control() {
            write!(f, " [ref={}]", self.node)?;
        }
        Ok(())
    }
}

/// The name of `role` on the web.
pub(super) fn role_name(role: Role) -> &'static str {
    match role {
        Role::Button | Role::DefaultButton => "button",
        Role::CheckBox => "checkbox",
        Role::RadioButton => "radio",
        Role::RadioGroup => "radiogroup",
        Role::Switch => "switch",
        Role::Slider => "slider",
        Role::SpinButton => "spinbutton",
        Role::TextInput
        | Role::MultilineTextInput
        | Role::PasswordInput => "textbox",
        Role::SearchInput => "searchbox",
        Role::ComboBox | Role::EditableComboBox => "combobox",
        Role::Label => "text",
        Role::Image => "img",
        Role::Link => "link",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::ListBox => "listbox",
        Role::ListBoxOption => "option",
        Role::Menu | Role::MenuListPopup => "menu",
        Role::MenuBar => "menubar",
        Role::MenuItem => "menuitem",
        Role::MenuItemCheckBox => "menuitemcheckbox",
        Role::MenuItemRadio => "menuitemradio",
        Role::TabList => "tablist",
        Role::Tab => "tab",
        Role::TabPanel => "tabpanel",
        Role::Tree => "tree",
        Role::TreeItem => "treeitem",
        Role::Table => "table",
        Role::Row => "row",
        Role::Cell => "cell",
        Role::ColumnHeader => "columnheader",
        Role::Dialog => "dialog",
        Role::AlertDialog => "alertdialog",
        Role::Tooltip => "tooltip",
        Role::Heading => "heading",
        Role::Toolbar => "toolbar",
        Role::Status => "status",
        Role::Alert => "alert",
        Role::ProgressIndicator => "progressbar",
        Role::DisclosureTriangle => "disclosure",
        Role::Canvas => "canvas",
        Role::ColorWell => "color",
        Role::Region => "region",
        _ => "group",
    }
}

/// The lines that differ from the outline `before` to `after`, those
/// that went with a `-` and those that came with a `+`. Empty when
/// none do.
pub fn changes(before: &str, after: &str) -> String {
    let before = before.lines().collect::<Vec<_>>();
    let after = after.lines().collect::<Vec<_>>();
    let mut text = String::new();
    write_changes(&before, &after, &mut text);
    text
}

/// The most pairs of lines that are compared with each other.
const MOST_PAIRS: usize = 1 << 20;

fn write_changes(old: &[&str], new: &[&str], text: &mut String) {
    let same_start =
        old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[same_start..], &new[same_start..]);
    let same_end = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old = &old[..old.len() - same_end];
    let new = &new[..new.len() - same_end];
    if (old.len() + 1) * (new.len() + 1) <= MOST_PAIRS {
        write_fewest_changes(old, new, text);
        return;
    }
    let anchors = anchors(old, new);
    if anchors.is_empty() {
        old.iter().for_each(|line| write_change('-', line, text));
        new.iter().for_each(|line| write_change('+', line, text));
        return;
    }
    let (mut i, mut j) = (0, 0);
    for (old_at, new_at) in anchors {
        write_changes(&old[i..old_at], &new[j..new_at], text);
        (i, j) = (old_at + 1, new_at + 1);
    }
    write_changes(&old[i..], &new[j..], text);
}

/// The lines that `old` and `new` have once each, as their indices in
/// both: the most of them that are in the same order.
fn anchors(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let new_at = once(new);
    let mut pairs = once(old)
        .into_iter()
        .filter_map(|(line, at)| Some((at?, (*new_at.get(line)?)?)))
        .collect::<Vec<_>>();
    pairs.sort_unstable();
    // The longest increasing subsequence of the indices in `new`:
    // the pair that ends the one of each length, and the pair before
    // each.
    let mut ends = Vec::<usize>::new();
    let mut before = Vec::with_capacity(pairs.len());
    for (at, pair) in pairs.iter().enumerate() {
        let length =
            ends.partition_point(|&end| pairs[end].1 < pair.1);
        before.push(length.checked_sub(1).map(|last| ends[last]));
        match ends.get_mut(length) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut found =
        iter::successors(ends.last().copied(), |&at| before[at])
            .map(|at| pairs[at])
            .collect::<Vec<_>>();
    found.reverse();
    found
}

/// The index of each line that `lines` has once, and `None` for the
/// others.
fn once<'a>(lines: &[&'a str]) -> HashMap<&'a str, Option<usize>> {
    let mut found = HashMap::new();
    for (at, &line) in lines.iter().enumerate() {
        found
            .entry(line)
            .and_modify(|at| *at = None)
            .or_insert(Some(at));
    }
    found
}

/// Writes the changes around the longest common subsequence.
fn write_fewest_changes(
    old: &[&str],
    new: &[&str],
    text: &mut String,
) {
    // Its length in what follows each pair of lines.
    let width = new.len() + 1;
    let mut follows = vec![0_u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            follows[i * width + j] = if old[i] == new[j] {
                follows[(i + 1) * width + j + 1] + 1
            } else {
                follows[(i + 1) * width + j]
                    .max(follows[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
        } else if j == new.len()
            || i < old.len()
                && follows[(i + 1) * width + j]
                    >= follows[i * width + j + 1]
        {
            write_change('-', old[i], text);
            i += 1;
        } else {
            write_change('+', new[j], text);
            j += 1;
        }
    }
}

/// Writes `line` of an outline after `sign`, without the dash that
/// starts it.
fn write_change(sign: char, line: &str, text: &mut String) {
    let line = line.trim_start().trim_start_matches("- ");
    let _ = writeln!(text, "{sign} {line}");
}

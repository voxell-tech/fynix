//! Naming a control.

use core::fmt;
use core::str::FromStr;

use accesskit::Action;
use bevy::ecs::entity::{
    Entity, EntityGeneration, EntityHashSet, EntityIndex,
};
use bevy::ecs::world::World;

use super::outline::{quoted, role_name, unquoted};
use super::{Accessible, read};

/// How many controls an error lists.
const LISTED: usize = 12;

/// What is between the names of a path.
const SEPARATOR: &str = " > ";

/// Names a control, as a user would tell another which one.
///
/// It is written as a path of names, `Details > Position > x`, each
/// in what the one before it names, with whatever is between them
/// left out. A name can be quoted and preceded by a role, as an
/// [`outline`](super::outline()) writes them: `button "Save"`.
///
/// A ref of an outline, `31v0` or `ref=31v0`, names that one control
/// for as long as it is there. A control may be called `31v0` too: it
/// is found where none has that ref, and `"31v0"` in quotes is the
/// name and never the ref.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Locator {
    Ref(Entity),
    /// The control with the ref, or else the one with the name.
    RefOrName(Entity, String),
    Path(Vec<Step>),
}

/// One name of a [`Locator`]'s path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The name of a role, as an outline writes it.
    pub role: Option<String>,
    pub name: String,
}

impl From<Entity> for Locator {
    fn from(node: Entity) -> Self {
        Self::Ref(node)
    }
}

impl From<&str> for Locator {
    fn from(text: &str) -> Self {
        let text = text.trim();
        if let Some(node) =
            text.strip_prefix("ref=").and_then(parse_ref)
        {
            return Self::Ref(node);
        }
        if let Some(node) = parse_ref(text) {
            return Self::RefOrName(node, text.into());
        }
        let mut path = Vec::new();
        let mut rest = Some(text);
        while let Some(text) = rest {
            let (step, after) = split_step(text);
            path.push(step);
            rest = after;
        }
        Self::Path(path)
    }
}

/// The first step of the path `text`, and the path after it.
fn split_step(text: &str) -> (Step, Option<&str>) {
    if let Some((step, after)) = quoted_step(text) {
        if after.trim().is_empty() {
            return (step, None);
        }
        if let Some(after) = after.strip_prefix(SEPARATOR) {
            return (step, Some(after));
        }
    }
    let (name, after) = match text.split_once(SEPARATOR) {
        Some((name, after)) => (name, Some(after)),
        None => (text, None),
    };
    let step = Step {
        role: None,
        name: name.trim().into(),
    };
    (step, after)
}

/// The quoted name `text` starts with and the role before it, and
/// the text after them.
fn quoted_step(text: &str) -> Option<(Step, &str)> {
    let (role, name) = text.trim_start().split_once('"')?;
    let role = match role.strip_suffix(' ') {
        Some(role)
            if role.chars().all(|c| c.is_ascii_lowercase()) =>
        {
            Some(role.into())
        }
        None if role.is_empty() => None,
        _ => return None,
    };
    let (name, after) = unquoted(name)?;
    Some((Step { role, name }, after))
}

impl FromStr for Locator {
    type Err = core::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(text.into())
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(role) = &self.role {
            write!(f, "{role} ")?;
        }
        f.write_str(&quoted(&self.name))
    }
}

/// `12v0`, as an entity writes itself.
fn parse_ref(text: &str) -> Option<Entity> {
    let (index, generation) = text.split_once('v')?;
    Some(Entity::from_index_and_generation(
        EntityIndex::from_raw_u32(index.parse().ok()?)?,
        EntityGeneration::from_bits(generation.parse().ok()?),
    ))
}

/// Why no control was found. Its text says what there is instead.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotFound {
    /// The control a ref named is gone, or not shown.
    Gone(Entity),
    /// Nothing is called that, or not where it was looked for.
    Nothing { step: String, there: Vec<String> },
    /// Several controls are called that.
    Several { step: String, found: Vec<String> },
}

impl fmt::Display for NotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |f: &mut fmt::Formatter<'_>, all: &[String]| {
            let listed = all.len().min(LISTED);
            f.write_str(&all[..listed].join(", "))?;
            match all.len() - listed {
                0 => Ok(()),
                more => write!(f, " and {more} more"),
            }
        };
        match self {
            Self::Gone(node) => write!(
                f,
                "the control {node} is not there now: read the \
                 interface again"
            ),
            Self::Nothing { step, there } if there.is_empty() => {
                write!(f, "nothing is called {step}")
            }
            Self::Nothing { step, there } => {
                write!(f, "nothing is called {step}. There is ")?;
                list(f, there)
            }
            Self::Several { step, found } => {
                write!(
                    f,
                    "{} are called {step}, so say which by its ref \
                     or by what it is in: ",
                    found.len()
                )?;
                list(f, found)
            }
        }
    }
}

impl core::error::Error for NotFound {}

/// The control `locator` names, among those shown.
pub fn find(
    world: &mut World,
    locator: impl Into<Locator>,
) -> Result<Accessible, NotFound> {
    let tree = read(world);
    find_in(&tree, &locator.into()).cloned()
}

/// The control `locator` names in `tree`.
///
/// A name matches as it is written, or else in any case, or else as
/// the first words of a name such as `Problems 3`.
pub fn find_in<'a>(
    tree: &'a [Accessible],
    locator: &Locator,
) -> Result<&'a Accessible, NotFound> {
    locate(tree, locator, Wanted::Any)
}

/// The control `locator` names in `tree` to request `action` of: of
/// several called the same, the one that answers it. A click is for
/// a button rather than for a field.
pub fn find_for<'a>(
    tree: &'a [Accessible],
    locator: &Locator,
    action: Action,
) -> Result<&'a Accessible, NotFound> {
    locate(tree, locator, Wanted::For(action))
}

/// What contains other parts and is called what `locator` names, in
/// `tree`: the panel, where [`find_in`] prefers the tab that opens
/// it, and not a section of the panel with the same name.
pub fn find_group_in<'a>(
    tree: &'a [Accessible],
    locator: &Locator,
) -> Result<&'a Accessible, NotFound> {
    locate(tree, locator, Wanted::Group)
}

#[derive(Clone, Copy, PartialEq)]
enum Wanted {
    Any,
    For(Action),
    Group,
}

fn locate<'a>(
    tree: &'a [Accessible],
    locator: &Locator,
    wanted: Wanted,
) -> Result<&'a Accessible, NotFound> {
    match locator {
        Locator::Ref(node) => {
            part_of(tree, *node).ok_or(NotFound::Gone(*node))
        }
        Locator::RefOrName(node, name) => {
            if let Some(part) = part_of(tree, *node) {
                return Ok(part);
            }
            let step = Step {
                role: None,
                name: name.clone(),
            };
            match locate_path(tree, &[step], wanted) {
                Err(NotFound::Nothing { .. }) => {
                    Err(NotFound::Gone(*node))
                }
                found => found,
            }
        }
        Locator::Path(path) => locate_path(tree, path, wanted),
    }
}

/// The part of `tree` that `node` is.
pub(super) fn part_of(
    tree: &[Accessible],
    node: Entity,
) -> Option<&Accessible> {
    tree.iter().find_map(|part| {
        if part.node == node {
            Some(part)
        } else {
            part_of(&part.children, node)
        }
    })
}

fn locate_path<'a>(
    tree: &'a [Accessible],
    path: &[Step],
    wanted: Wanted,
) -> Result<&'a Accessible, NotFound> {
    let mut scopes = vec![(tree, String::new())];
    for (at, step) in path.iter().enumerate() {
        let is_last = at + 1 == path.len();
        let mut there = Vec::new();
        for (scope, within) in &scopes {
            collect(scope, within, &mut there);
        }
        // One scope can be in another.
        let mut seen = EntityHashSet::default();
        there.retain(|found| seen.insert(found.part.node));
        let mut found = matching(
            &there,
            step,
            is_last && wanted != Wanted::Group,
        );
        if found.is_empty() {
            return Err(NotFound::Nothing {
                step: step.to_string(),
                there: alternatives(&there, step),
            });
        }
        if is_last {
            let answers = |part: &Accessible, action| {
                part.actions.contains(&action)
            };
            let mut prefer = |fits: &dyn Fn(&Accessible) -> bool| {
                if found.iter().any(|found| fits(found.part)) {
                    found.retain(|found| fits(found.part));
                }
            };
            match wanted {
                Wanted::Any => {}
                Wanted::Group => {
                    prefer(&|part| !part.is_control());
                    // A panel, and a section of it called the same.
                    let outermost = found[0].part;
                    if found[1..].iter().all(|found| {
                        contains(outermost, found.part.node)
                    }) {
                        return Ok(outermost);
                    }
                }
                Wanted::For(action) => {
                    prefer(&|part| answers(part, action));
                    if action == Action::Click {
                        prefer(&|part| {
                            !answers(part, Action::SetValue)
                        });
                    }
                }
            }
            if let [only] = found[..] {
                return Ok(only.part);
            }
            let found = found
                .iter()
                .map(|found| match found.within.as_str() {
                    "" => found.part.to_string(),
                    within => format!("{} in {within}", found.part),
                })
                .collect();
            return Err(NotFound::Several {
                step: step.to_string(),
                found,
            });
        }
        scopes = found
            .drain(..)
            .map(|found| {
                let children = found.part.children.as_slice();
                (children, format!("{:?}", found.part.name))
            })
            .collect();
    }
    Err(NotFound::Nothing {
        step: "\"\"".into(),
        there: Vec::new(),
    })
}

/// A part of a tree, and the name of the nearest named part it is in.
struct Found<'a> {
    part: &'a Accessible,
    within: String,
}

fn collect<'a>(
    tree: &'a [Accessible],
    within: &str,
    found: &mut Vec<Found<'a>>,
) {
    for part in tree {
        found.push(Found {
            part,
            within: within.into(),
        });
        let named = format!("{:?}", part.name);
        let within =
            if part.name.is_empty() { within } else { &named };
        collect(&part.children, within, found);
    }
}

/// What `step` names among `there`: controls before groups, and
/// groups before plain text.
fn matching<'a, 'b>(
    there: &'b [Found<'a>],
    step: &Step,
    is_last: bool,
) -> Vec<&'b Found<'a>> {
    let has_role = |part: &Accessible| {
        step.role
            .as_deref()
            .is_none_or(|role| role_name(part.role) == role)
    };
    let wanted = step.name.to_lowercase();
    let ways: [&dyn Fn(&str) -> bool; 3] = [
        &|name| name == step.name,
        &|name| name.to_lowercase() == wanted,
        &|name| {
            !wanted.is_empty()
                && name
                    .to_lowercase()
                    .strip_prefix(&wanted)
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(|next| !next.is_alphanumeric())
        },
    ];
    let kinds: [&dyn Fn(&Accessible) -> bool; 3] = [
        &|part| {
            if is_last {
                part.is_control()
            } else {
                !part.children.is_empty()
            }
        },
        &|part| is_last && !part.is_text(),
        &|part| is_last && part.is_text(),
    ];
    for is_called in ways {
        for is_kind in kinds {
            let found = there
                .iter()
                .filter(|found| {
                    is_kind(found.part)
                        && has_role(found.part)
                        && is_called(&found.part.name)
                })
                .collect::<Vec<_>>();
            if !found.is_empty() {
                return found;
            }
        }
    }
    Vec::new()
}

fn contains(part: &Accessible, node: Entity) -> bool {
    part_of(&part.children, node).is_some()
}

/// What to say there is instead of `step`: what is called something
/// like it, or else the first controls there are.
fn alternatives(there: &[Found], step: &Step) -> Vec<String> {
    let wanted = step.name.to_lowercase();
    let described = |found: &Found| found.part.to_string();
    let named = there
        .iter()
        .filter(|found| !found.part.name.is_empty())
        .collect::<Vec<_>>();
    let close = named
        .iter()
        .filter(|found| {
            let name = found.part.name.to_lowercase();
            name.contains(&wanted) || wanted.contains(&name)
        })
        .map(|found| described(found))
        .collect::<Vec<_>>();
    if !close.is_empty() {
        return close;
    }
    let others = named
        .iter()
        .filter(|found| !found.part.is_text())
        .map(|found| described(found))
        .collect::<Vec<_>>();
    if !others.is_empty() {
        return others;
    }
    there
        .iter()
        .filter(|found| found.part.is_control())
        .map(described)
        .collect()
}

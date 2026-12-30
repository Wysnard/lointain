//! How the sidebar's rows move when one opens, closes or folds: all that move, move together.
//! Nothing fades: a row that leaves is cut by the row closing over it, a tab that opens slides down
//! from behind the row above it as the rows under it make way.
//!
//! The order drawn last is kept here and compared with the order about to be drawn, so every way
//! a row comes or goes (a click, a key, Undo, an agent) moves the same without saying so. The view
//! compares them itself (`look`, before it draws a row): worked out in `poll`, the first frame of a
//! change would be drawn without it. `poll` forgets it once the rows are in place.

use std::collections::HashMap;

use lointain_core::{FolderId, Section, Space, SpaceId, TabId};
use rune::{Anim, Curve, Edge, El, Effect, Reveal, Transition};

pub(super) use crate::motion::MOVE as ROW;
use crate::motion::{cut, from_behind};
use crate::state::State;

/// When every row has landed, in seconds after the change.
const SETTLED: f64 = 0.35;

/// A row of the list, or a folder's header with whether it is open.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Item {
    Tab(TabId),
    Folder(FolderId, bool),
    NewTab,
}

/// The part of the list a row is in: its section, and its folder if it has one.
type Home = (Option<Section>, Option<FolderId>);

/// How a row that was not there before arrives.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Arrival {
    /// It is simply there: a Space switch, a folder's rows (their folder uncovers them), a drop.
    #[default]
    Whole,
    /// Slid down from behind the row above it: a tab that opens.
    FromAbove,
}

/// The order last drawn, and what the last change to it asks of the rows.
#[derive(Default, Debug)]
pub struct RowMotion {
    space: Option<SpaceId>,
    order: Vec<(Item, Home)>,
    /// The one tab the change opened.
    arrived: Option<TabId>,
    /// The last change was within one Space, with motion on: what left is cut, not just gone.
    cut: bool,
    /// Rows are on their way: since the clock said, once `poll` has seen it.
    moving: Option<Option<f64>>,
    /// The folder the change opened.
    opened: Option<FolderId>,
    /// One row left, and nothing else.
    one_left: bool,
    /// The tab on screen when last drawn, and the one before it.
    active: Option<TabId>,
    unlit: Option<TabId>,
}

/// The list from top to bottom, as `sidebar_content` draws it.
fn order_of(sp: &Space) -> Vec<(Item, Home)> {
    let mut v: Vec<(Item, Home)> = Vec::with_capacity(sp.tabs.len() + sp.kept.len() + sp.folders.len() + 1);
    let folder = |v: &mut Vec<(Item, Home)>, f: &lointain_core::Folder| {
        v.push((Item::Folder(f.id, f.open), (Some(f.section), None)));
        if f.open {
            v.extend(f.tabs.iter().map(|&t| (Item::Tab(t), (Some(f.section), Some(f.id)))));
        }
    };
    v.extend(sp.kept.iter().map(|&t| (Item::Tab(t), (Some(Section::Kept), None))));
    sp.folders_in(Section::Kept).for_each(|f| folder(&mut v, f));
    v.push((Item::NewTab, (None, None)));
    sp.own_folders().for_each(|f| folder(&mut v, f));
    v.extend(crate::drag::rendered_tab_rows(sp).into_iter().map(|(_, t)| (Item::Tab(t), (Some(Section::Regular), None))));
    sp.agent_folders().for_each(|f| folder(&mut v, f));
    v
}

impl RowMotion {
    /// Compares the list about to be drawn with the last one. Drawing the same list again
    /// changes nothing, so the view may call it as often as it likes.
    fn update(&mut self, sp: &Space, reduced_motion: bool) {
        if self.active != sp.active {
            self.unlit = std::mem::replace(&mut self.active, sp.active);
        }
        let order = order_of(sp);
        if self.space == Some(sp.id) && self.order == order {
            return;
        }
        let was = std::mem::replace(&mut self.order, order);
        let same_space = self.space.replace(sp.id) == Some(sp.id);
        self.arrived = None;
        self.cut = same_space && !reduced_motion;
        self.moving = self.cut.then_some(None);
        self.opened = None;
        if !self.cut {
            return;
        }
        let old: HashMap<Item, Home> = was.iter().copied().collect();
        self.opened = self.order.iter().find_map(|(i, _)| match *i {
            Item::Folder(f, true) if old.contains_key(&Item::Folder(f, false)) => Some(f),
            _ => None,
        });
        let now: std::collections::HashSet<Item> = self.order.iter().map(|o| o.0).collect();
        self.one_left = old.keys().filter(|i| !now.contains(i)).count() == 1;
        // One new row, not a folder opening on several.
        let was_folded = |t: TabId| sp.folders.iter().any(|f| f.tabs.contains(&t) && !old.contains_key(&Item::Folder(f.id, f.open)));
        let mut new = self.order.iter().filter_map(|(i, _)| match *i {
            Item::Tab(t) if !old.contains_key(i) && !was_folded(t) => Some(t),
            _ => None,
        });
        if let (Some(t), None) = (new.next(), new.next()) {
            self.arrived = Some(t);
        }
    }

    /// Once every row is in place, forgets the last change. True when that is to be drawn: only a
    /// folder that opened looks different for it, and the browser at rest draws nothing.
    pub fn poll(&mut self, clock: f64, tx: &mut rune::Tx) -> bool {
        let Some(since) = self.moving.as_mut() else { return false };
        let since = *since.get_or_insert(clock);
        if clock - since < SETTLED {
            tx.wake_after(std::time::Duration::from_secs_f64(SETTLED - (clock - since)));
            return false;
        }
        self.moving = None;
        self.arrived = None;
        self.opened.take().is_some()
    }

    /// The tab that was on screen before this one: its light goes out at once.
    pub(super) fn went_out(&self, id: TabId) -> bool {
        self.unlit == Some(id)
    }

    /// Folder `id` is on its way open.
    pub(super) fn opening(&self, id: FolderId) -> bool {
        self.opened == Some(id)
    }

    /// The Space is drawn for the first time, or motion is off: nothing in it arrives.
    pub(super) fn whole(&self) -> bool {
        !self.cut
    }

    pub(super) fn arrival_of(&self, id: TabId) -> Arrival {
        if self.arrived == Some(id) { Arrival::FromAbove } else { Arrival::Whole }
    }

    /// How a part of the list moves (New tab, a folder with its rows, the loose tabs). Every Space
    /// draws the same parts, so on a switch they land where the new one has them.
    pub(super) fn part(&self) -> Anim {
        if self.cut { ROW.into() } else { Anim::INSTANT }
    }

    /// `part` of the list, with how rows leave it: closed over by the next one, or just gone with
    /// their Space. A spring's last points take it as long as all the rest, so what is by then cut
    /// to a sliver goes at a set time: a row is shorter than a folder's rows, and is there sooner.
    pub(super) fn leaving(&self, part: El) -> El {
        if !self.cut {
            return part.child_exit(Transition::none());
        }
        part.child_exit(cut()).child_exit_motion(Curve::linear(if self.one_left { 0.125 } else { 0.21 }))
    }

    /// How a folder, or the rows of one that opens, arrives: uncovered from the top, or just
    /// there with its Space.
    pub(super) fn open(&self) -> Transition {
        if self.cut { uncover() } else { Transition::none() }
    }
}

/// Looks at the list about to be drawn; the sidebar calls it before it draws any row.
pub(super) fn look(s: &State, reduced_motion: bool) {
    s.row_motion.borrow_mut().update(s.b.current(), reduced_motion);
}

/// Shown from its top edge down, as the rows under it make way.
fn uncover() -> Transition {
    Transition { insertion: Effect { reveal: Some(Reveal { edge: Edge::Top, feather: 1.0 }), ..Effect::IDENTITY }, ..cut() }
}

/// How a row arrives.
pub(super) fn arrive(a: Arrival) -> Transition {
    match a {
        Arrival::Whole => Transition::none(),
        Arrival::FromAbove => Transition { insertion: from_behind(Edge::Top), ..cut() },
    }
}

//! How the sidebar's rows move when one opens, closes or folds: the row that changed goes first
//! and the rows under it follow a beat apart, or together when they are pushed down by more than
//! one row, where the first to go would run into the ones still waiting. Nothing fades: a row that leaves is cut by the row
//! closing over it, one that arrives is uncovered as the rows under it make way.
//!
//! The order drawn last is kept here and compared with the order about to be drawn, so every way
//! a row comes or goes (a click, a key, Undo, an agent) moves the same without saying so. The view
//! compares them itself (`look`, before it draws a row): worked out in `poll`, the first frame of a
//! change would be drawn without its delays. `poll` forgets them once the rows are in place, so
//! what moves the rows for another reason later does not play them again.

use std::collections::HashMap;

use lointain_core::{FolderId, Section, Space, SpaceId, TabId};
use rune::{Anim, AnimExt, Curve, Edge, El, Effect, Reveal, Spring, SpringPair, Transition};

use crate::state::State;

/// A row's own movement: quick, and it stops where it lands.
pub(super) const ROW: Spring = Spring::new(0.2, 0.0);
/// How long after the row above it each row sets off, in seconds.
const BEAT: f32 = 0.024;
/// Rows further down than this go together, so a long list is as quick as a short one.
const MAX_BEATS: u8 = 5;

/// When the last row has landed, in seconds after the change: its beats, then its own movement.
const SETTLED: f64 = 0.45;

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
    /// Uncovered from its top edge.
    Uncovered,
    /// Slid in from the page, which a link opened behind it comes from.
    FromPage,
}

/// The order last drawn, and what the last change to it asks of the rows.
#[derive(Default, Debug)]
pub struct RowMotion {
    space: Option<SpaceId>,
    order: Vec<(Item, Home)>,
    beats: HashMap<Item, u8>,
    arrived: Option<(TabId, Arrival)>,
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
        self.beats.clear();
        self.arrived = None;
        self.cut = same_space && !reduced_motion;
        self.moving = self.cut.then_some(None);
        self.opened = None;
        if !self.cut {
            return;
        }
        let old: HashMap<Item, Home> = was.iter().copied().collect();
        let place: HashMap<Item, usize> = was.iter().enumerate().map(|(n, (i, _))| (*i, n)).collect();
        let first = was.iter().zip(&self.order).take_while(|(a, b)| a == b).count();
        // One that changed its part of the list is what moved: it leads, and does not follow.
        let followers = self.order.iter().enumerate().skip(first).filter(|(_, (i, home))| old.get(i) == Some(home));
        let mut beat = 0;
        let mut carried = None;
        for (n, &(i, (_, folder))) in followers {
            // A folder that follows carries its rows: they take no beat of their own, or the
            // folder under it would wait for each and be run into.
            if folder.is_some() && folder == carried {
                continue;
            }
            if let Item::Folder(f, _) = i {
                carried = Some(f);
            }
            if n > place[&i] + 1 {
                continue;
            }
            self.beats.insert(i, beat);
            beat = (beat + 1).min(MAX_BEATS);
        }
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
            self.arrived = Some((t, if sp.active == Some(t) { Arrival::Uncovered } else { Arrival::FromPage }));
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
        self.beats.clear();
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

    pub(super) fn beat_of_tab(&self, id: TabId) -> u8 {
        self.beats.get(&Item::Tab(id)).copied().unwrap_or(0)
    }

    pub(super) fn arrival_of(&self, id: TabId) -> Arrival {
        self.arrived.filter(|a| a.0 == id).map(|a| a.1).unwrap_or_default()
    }

    /// When a folder with its rows sets off, and a section of folders with its first.
    pub(super) fn folder(&self, id: FolderId, open: bool) -> Anim {
        self.part(self.beats.get(&Item::Folder(id, open)))
    }

    pub(super) fn new_tab(&self) -> Anim {
        self.part(self.beats.get(&Item::NewTab))
    }

    /// When the loose tabs set off: with their first row.
    pub(super) fn loose(&self, first: Option<TabId>) -> Anim {
        self.part(first.and_then(|t| self.beats.get(&Item::Tab(t))))
    }

    /// Every Space draws the same parts, so on a switch they land where the new one has them.
    fn part(&self, beat: Option<&u8>) -> Anim {
        if self.cut { after(beat.copied().unwrap_or(0)) } else { Anim::INSTANT }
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

pub(super) fn after(beats: u8) -> Anim {
    ROW.delay(f32::from(beats) * BEAT)
}

/// The row's place closes and what is left of it is cut at the seam. Rune ends every exit with a
/// fade: it is held to the last hundredth, when nothing of the row shows.
fn cut() -> Transition {
    Transition::identity().hold_layout().fade_last(0.01).springs(SpringPair::new(ROW, ROW))
}

/// Shown from its top edge down, as the rows under it make way.
fn uncover() -> Transition {
    Transition {
        insertion: Effect { reveal: Some(Reveal { edge: Edge::Top, feather: 1.0 }), ..Effect::IDENTITY },
        ..cut()
    }
}

/// How a row arrives, in a sidebar `width` wide.
pub(super) fn arrive(a: Arrival, width: f32, on_right: bool) -> Transition {
    match a {
        Arrival::Whole => Transition::none(),
        Arrival::Uncovered => uncover(),
        Arrival::FromPage => Transition {
            insertion: Effect { offset: rune::Vec2 { x: if on_right { -width } else { width }, y: 0.0 }, ..Effect::IDENTITY },
            ..cut()
        },
    }
}

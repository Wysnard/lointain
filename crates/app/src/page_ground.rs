//! The colour behind a website while the sidebar slides. The page keeps its smaller size all the
//! way (`page_card_rect`) and a website has no card behind it (`page_without_card`), so the window
//! showed as a grey band beside it, which snapped shut as the page took its new size. The page is
//! asked for its own colour as the slide starts, and its place is painted with that.

use lointain_core::TabId;
use lointain_engine::Command;
use rune::{Color, El, el};

use crate::look::Look;
use crate::state::State;

/// Its body's colour, or the document's: the first that is opaque.
const COLOUR_JS: &str = "(()=>{for(const e of [document.body,document.documentElement]){if(!e)continue;\
const c=getComputedStyle(e).backgroundColor,m=c.match(/[\\d.]+/g);\
if(c.startsWith('rgb')&&m&&(m[3]===undefined||+m[3]>0.95))return m.slice(0,3).map(Number)}return null})()";

#[derive(Default)]
pub struct PageGround {
    asked: Option<(u64, TabId)>,
    /// The last page that answered, at the address it had: opening the sidebar again needs its
    /// colour from the first frame.
    known: Option<(TabId, String, Color)>,
}

/// Asks the page on screen for its colour. Not in a headless run, which has no page window.
pub(crate) fn ask(s: &mut State) {
    if s.bar_inline {
        return;
    }
    let Some(t) = s.b.current().active.filter(|&t| crate::bare_page(s, t)) else { return };
    let id = crate::ipc::next_cdp_id();
    s.page_ground.asked = Some((id, t));
    let params = serde_json::json!({ "expression": COLOUR_JS, "returnByValue": true }).to_string();
    s.engine.send(Command::Cdp { id, tab: t.into(), method: "Runtime.evaluate".into(), params });
}

/// The page's answer. None when it is not one to this; true when it is to be drawn now.
pub(crate) fn on_cdp_result(s: &mut State, id: u64, ok: bool, result: &str) -> Option<bool> {
    let (_, tab) = s.page_ground.asked.take_if(|a| a.0 == id)?;
    let url = s.b.tab(tab).map(|t| t.url.clone())?;
    let said = if ok { colour(result) } else { None };
    s.page_ground.known = said.map(|c| (tab, url, c));
    Some(s.sidebar_anim.is_some())
}

/// Three numbers from 0 to 255, or nothing: the page may answer anything.
fn colour(result: &str) -> Option<Color> {
    let v: serde_json::Value = serde_json::from_str(result).ok()?;
    let said = v.pointer("/result/value")?.as_array().filter(|a| a.len() == 3)?;
    let mut c = 0;
    for n in said {
        c = c << 8 | n.as_f64().filter(|n| (0.0..=255.0).contains(n))? as u32;
    }
    Some(Color::srgb(c))
}

/// The place `[x, y, w, h]` of a sliding website, painted. White when the page has not said: it is
/// what Chromium draws behind one with no colour of its own.
pub(crate) fn view(s: &State, l: &Look, [x, y, w, h]: [f32; 4]) -> Option<El> {
    s.sidebar_anim?;
    let t = s.b.current().active.filter(|&t| crate::bare_page(s, t))?;
    let known = s.page_ground.known.as_ref().filter(|k| k.0 == t && s.b.tab(t).is_some_and(|t| t.url == k.1));
    let fill = known.map_or(l.sheet, |k| k.2);
    Some(el().key("page-ground").absolute(x, y).w(w).h(h).radius(s.theme.radius.page).fill(fill).inert())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The band beside the page is the page's own colour while the sidebar slides, from the second
    /// slide's first frame too, and nothing is left of it at rest or for another page.
    #[test]
    fn a_sliding_website_stands_on_its_own_colour() {
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        (s.engine, s.engine_live, s.bar_inline) = (engine, true, false);
        let (a, b) = (s.b.current().tabs[0], s.b.current().tabs[1]);
        s.b.select_tab(a).unwrap();
        for id in [a, b] {
            s.pages.attach_live(id, s.b.tab_jar(id));
        }
        let l = crate::view::look(&s);
        let place = [252.0, 8.0, 1060.0, 844.0];
        assert!(view(&s, &l, place).is_none(), "at rest");
        s.sidebar = false;
        s.step_sidebar(1.0, false);
        assert!(view(&s, &l, place).is_some(), "painted before the page has answered");
        let id = replay.borrow().sent.iter().find_map(|c| if let Command::Cdp { id, tab, .. } = c { (*tab == a.into()).then_some(*id) } else { None }).expect("the page is asked");
        assert_eq!(on_cdp_result(&mut s, id + 1, true, "{}"), None, "another's answer");
        assert_eq!(on_cdp_result(&mut s, id, true, r#"{"result":{"value":[13,17,23]}}"#), Some(true));
        assert_eq!(s.page_ground.known.as_ref().unwrap().2, Color::srgb(0x0D1117));
        s.step_sidebar(2.0, false);
        assert!(view(&s, &l, place).is_none(), "landed");
        s.b.select_tab(b).unwrap();
        s.sidebar = true;
        s.step_sidebar(3.0, false);
        assert!(s.page_ground.known.as_ref().is_some_and(|k| k.0 != b), "the first page's colour is not the second's");
    }

    #[test]
    fn only_three_numbers_are_a_colour() {
        assert!(colour(r#"{"result":{"value":[13,17,23]}}"#).is_some());
        for bad in [r#"{"result":{"value":null}}"#, r#"{"result":{"value":[1,2]}}"#, r#"{"result":{"value":[1,2,300]}}"#, r#"{"result":{"value":["a",2,3]}}"#, "no"] {
            assert!(colour(bad).is_none(), "{bad}");
        }
    }
}

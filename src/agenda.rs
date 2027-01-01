//! When the calendar on the internet is asked, and what is done with its answer. How it is read is in ical.rs.
//! Its address is a secret: whoever knows it can read the calendar. So it is only in the settings, and no message repeats it.

use crate::ical::{self, Dates, Meet};
use crate::pills::Told;
use crate::store::Kind;
use crate::{aside, day, pretended, send, weather, App, Mail};

const EACH: i64 = 30 * 60_000;
/// More than that is no calendar.
const MOST: usize = 24 << 20;

#[derive(Default)]
pub struct Agenda {
    /// Answers to an older question are not listened to.
    turn: u32,
    busy: bool,
    due: i64,
    tries: u32,
    /// What went wrong the last time.
    pub said: &'static str,
    /// The one that somebody does not want to see any more.
    pub gone: Option<(i64, String)>,
}

/// How long to wait after so many tries that failed.
fn pause(tries: u32) -> i64 { (60_000i64 << tries.min(5)).min(EACH) }

fn fetch(link: &str) -> Result<Dates, &'static str> {
    const AWAY: &str = "The calendar can't be reached right now.";
    let text = if pretended().is_empty() {
        let (host, path) = ical::address(link).ok_or("This is not the address of a calendar.")?;
        weather::ask(&host, &path, "Yugen", MOST, |_| {}).map_err(|_| AWAY)?
    } else { std::env::var_os("SERENITY_ICS").and_then(|f| std::fs::read(f).ok()).ok_or(AWAY)? };
    ical::read(&String::from_utf8_lossy(&text), day::now()).ok_or("There is no calendar at this address.")
}

impl App {
    /// Asks again when it is time. Called at least once a minute, and the clock on the wall counts, so nothing is missed while the PC sleeps.
    pub fn agenda_clock(&mut self) {
        let now = day::now();
        let wanted = !self.st.agenda.link.is_empty() && (self.st.isle.on && self.st.isle.meets || self.st.widgets.iter().any(|w| w.kind == Kind::Calendar));
        let a = &mut self.news.agenda;
        // A clock that was set back must not stop it for long.
        if !wanted || a.busy || now < a.due && a.due - now <= EACH { return }
        (a.busy, a.turn) = (true, a.turn + 1);
        let (turn, link) = (a.turn, self.st.agenda.link.clone());
        aside(move || { let found = fetch(&link); send(Mail::Pill(Told::Dates(turn, found))) });
    }

    pub fn agenda_told(&mut self, turn: u32, found: Result<Dates, &'static str>) {
        let a = &mut self.news.agenda;
        if turn != a.turn { return }
        a.busy = false;
        match found {
            Ok(dates) => { (a.tries, a.said, a.due) = (0, "", day::now() + EACH); ical::keep(dates) }
            // What was known before stays.
            Err(why) => { (a.said, a.due) = (why, day::now() + pause(a.tries)); a.tries += 1 }
        }
        self.desk.stale();
        (self.isle.stale, self.panel.stale) = (true, true);
    }

    /// Another calendar, or none.
    pub fn agenda_from(&mut self, link: String) {
        self.st.agenda.link = link;
        let turn = self.news.agenda.turn + 1;
        self.news.agenda = Agenda { turn, ..Default::default() };
        ical::keep(Dates::default());
        self.desk.stale();
        (self.isle.stale, self.panel.stale) = (true, true);
        self.agenda_clock();
    }

    /// Whether its first answer is still on the way.
    pub fn agenda_waits(&self) -> bool { self.news.agenda.busy }

    /// The appointment that a pill is for.
    pub fn soon(&self) -> Option<Meet> {
        let all = ical::all();
        all.soon(day::now(), self.st.agenda.before as i64).filter(|m| self.news.agenda.gone.as_ref() != Some(&(m.start, m.name.clone()))).cloned()
    }
}

/// How long it is until something begins.
pub fn until(left: i64) -> String { if left <= 0 { "now".into() } else { format!("in {} min", (left + 59_999) / 60_000) } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_asks_less_often_while_nobody_answers() {
        assert_eq!((0..8).map(|n| pause(n) / 60_000).collect::<Vec<_>>(), [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!((until(600_000), until(540_001), until(1), until(0), until(-60_000)), ("in 10 min".into(), "in 10 min".into(), "in 1 min".into(), "now".into(), "now".into()));
    }

    #[test]
    fn the_address_is_in_no_part_that_is_given_away() {
        let mut st = crate::store::State::default();
        st.agenda.link = "https://a.com/secret".into();
        let all = serde_json::to_value(&st).unwrap();
        for part in ["look", "bar", "menu", "isle", "widgets"] { assert!(all.get(part).is_some() && !all[part].to_string().contains("secret"), "{part}") }
        assert!(all.to_string().contains("secret"));
    }
}

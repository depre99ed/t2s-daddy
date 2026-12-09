//! Which radio station the player is on, as far as the mixer shows it.
//!
//! What the probe's logs of two sessions say (`docs`, `radio-analyse.md`): the title's mixer has
//! 64 groups; the radio's music sounds in a group of its own, from index 15 up, steady at about
//! 188 frames a second, which appears when a station starts and goes when it ends; a station
//! sometimes hands over to another group by itself (the next piece, with no input); opening
//! the station list and browsing it silences the station for a while; pairs of groups that last
//! about a second sound at a double tap of the d-pad's left. Nothing says which station a group
//! belongs to, so the station is **learned** (the player makes the gesture on it), as the set of
//! groups that sounded then, and **followed**: a group of the set sounding in a vehicle is the
//! Spotify station; when it falls silent and another group starts with no station input just
//! before, the station has handed over and the new group joins the set (until the player leaves
//! it). A new group that follows a station input is another station.
//!
//! Pure: it is given what the mixer and the pad showed in each tick, and answers what the radio
//! should do. The mixer's and the pad's side is in `radio.rs`.

use std::time::{Duration, Instant};

pub(crate) const GROUPS: usize = 64;
/// The groups below are the title's own (ambience, vehicle, effects); 62 and 63 are loud
/// effects and the pad's haptics. The radio's music was only ever seen from 15 up.
const CAND_LO: usize = 13;
const CAND_HI: usize = 61;
/// The groups a station can be (a bit each).
pub(crate) const CANDIDATES: u64 = ((1u64 << (CAND_HI + 1)) - 1) & !((1u64 << CAND_LO) - 1);

/// Louder than this (about -55 dB) a group sounds.
const SOUND: f32 = 0.0018;
/// A group sounds in a tick when at least this many of its frames did (nine make a tick).
const MIN_FRAMES: u16 = 2;
/// A group is live once it has sounded without a break for this long.
const LIVE_AFTER: Duration = Duration::from_millis(150);
/// The station's group may fall silent this long, handing over, before it counts as gone.
const HANDOVER: Duration = Duration::from_millis(1500);
/// A station input (a button that changes station) counts for this long after it.
pub(crate) const INPUT_WINDOW: Duration = Duration::from_millis(2000);
/// After the list closes, the station gets this long to come back before it is given up.
const RESUME_WAIT: Duration = Duration::from_millis(3000);
/// Another group is another station once it has sounded for this long.
const FOREIGN_AFTER: Duration = Duration::from_millis(1200);
/// A group is part of a station to learn once it has sounded this long.
const LEARN_AFTER: Duration = Duration::from_millis(1000);
/// The station that played this recently is the one learned, though it is silent now (the pad's
/// bumpers, the list: the radio stops at once, and the key comes after).
const RECENT: Duration = Duration::from_millis(3000);
/// Groups that started within this of the oldest one belong to the same station (a station can
/// sound in three groups at once).
const LEARN_TOGETHER: Duration = Duration::from_millis(400);

/// What the mixer carried during one tick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// The loudest sample of each group (linear, before our own silence).
    pub peak: [f32; GROUPS],
    /// The frames each group sounded in.
    pub frames: [u16; GROUPS],
}

impl Default for Window {
    fn default() -> Self {
        Window { peak: [0.0; GROUPS], frames: [0; GROUPS] }
    }
}

/// What the game and the player were doing during the tick.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Context {
    /// In a vehicle, in play (no pause, menu, map or cut scene).
    pub vehicle: bool,
    /// The station list is held open (the d-pad's left, held).
    pub list_hold: bool,
    /// How long ago a button that changes station was last pressed or let go (`None`: never).
    pub input_age: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    /// Out of the vehicle, or the game paused.
    Vehicle,
    /// Another station came after a station input.
    Foreign,
    /// The radio fell silent with no one asking, or did not come back after the list.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Entered,
    /// The station handed over to these groups (a mask).
    Adopted(u64),
    /// The list is open (or was) and the station is silent for now.
    Suspended,
    Resumed,
    Left(Left),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Off,
    On,
    Suspended,
}

/// What the radio should do after a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Decision {
    /// Spotify plays.
    pub spotify: bool,
    /// The groups the game's own music is silenced in (a mask).
    pub mute: u64,
    /// The loudest sample of the station's groups this tick.
    pub peak: f32,
    pub event: Option<Event>,
}

#[derive(Debug)]
pub(crate) struct Tracker {
    learned: u64,
    chain: u64,
    state: State,
    heard_since: [Option<Instant>; GROUPS],
    chain_last_heard: Option<Instant>,
    list_closed_at: Option<Instant>,
    /// The last station-like groups that had sounded steadily, and when they last did.
    recent: Option<(u64, Instant)>,
}

impl Default for Tracker {
    fn default() -> Self {
        Tracker { learned: 0, chain: 0, state: State::Off, heard_since: [None; GROUPS], chain_last_heard: None, list_closed_at: None, recent: None }
    }
}

fn bit(i: usize) -> u64 {
    1u64 << i
}

/// The groups in `mask`, as `24,26` (what `LARP_SPOTIFY_STATION` holds).
pub(crate) fn mask_text(mask: u64) -> String {
    let list: Vec<String> = (0..GROUPS).filter(|i| mask & bit(*i) != 0).map(|i| i.to_string()).collect();
    list.join(",")
}

/// `LARP_SPOTIFY_STATION`: group numbers, comma separated. `None`: nothing usable (a number
/// outside the groups a station can be is refused, not skipped).
pub(crate) fn parse_mask(text: &str) -> Option<u64> {
    let mut mask = 0u64;
    for part in text.split([',', ' ', ';']).filter(|p| !p.is_empty()) {
        let n: usize = part.parse().ok()?;
        if !(CAND_LO..=CAND_HI).contains(&n) {
            return None;
        }
        mask |= bit(n);
    }
    (mask != 0).then_some(mask)
}

impl Tracker {
    pub(crate) fn new(learned: u64) -> Self {
        let learned = learned & CANDIDATES;
        Tracker { learned, chain: learned, ..Tracker::default() }
    }

    pub(crate) fn learned(&self) -> u64 {
        self.learned
    }

    /// The station the tracker follows now (what was learned and what it handed over to).
    pub(crate) fn chain(&self) -> u64 {
        self.chain
    }

    /// The Spotify station is the one the player is on (or on again in a moment).
    pub(crate) fn selected(&self) -> bool {
        self.state != State::Off
    }

    /// The Spotify station plays now.
    pub(crate) fn playing(&self) -> bool {
        self.state == State::On
    }

    /// The groups sounding now that could be the station the player listens to: the oldest
    /// live group and those that started together with it. `0` when none has sounded long
    /// enough (a station that has just changed, a silent radio).
    pub(crate) fn heard_station(&self, now: Instant) -> u64 {
        let live = |i: usize| self.heard_since[i].is_some_and(|t| now.saturating_duration_since(t) >= LEARN_AFTER);
        let oldest = (CAND_LO..=CAND_HI).filter(|&i| live(i)).filter_map(|i| self.heard_since[i]).min();
        let Some(oldest) = oldest else { return 0 };
        (CAND_LO..=CAND_HI)
            .filter(|&i| live(i) && self.heard_since[i].is_some_and(|t| t.saturating_duration_since(oldest) <= LEARN_TOGETHER))
            .fold(0, |m, i| m | bit(i))
    }

    /// Makes the station the player listened to just before the call the Spotify station: the
    /// groups sounding steadily now ([`Self::heard_station`]), else those that did in the last
    /// [`RECENT`] seconds. The set learned, or `None` when there is none.
    pub(crate) fn learn(&mut self, now: Instant) -> Option<u64> {
        let mut mask = self.heard_station(now);
        if mask == 0 {
            mask = self.recent.filter(|(_, t)| now.saturating_duration_since(*t) <= RECENT).map_or(0, |(m, _)| m);
        }
        if mask == 0 {
            return None;
        }
        self.learned = mask;
        self.chain = mask;
        Some(mask)
    }

    /// One tick.
    pub(crate) fn step(&mut self, now: Instant, w: &Window, ctx: Context) -> Decision {
        let mut live = 0u64;
        for i in 0..GROUPS {
            if w.peak[i] > SOUND && w.frames[i] >= MIN_FRAMES {
                let since = *self.heard_since[i].get_or_insert(now);
                if now.saturating_duration_since(since) >= LIVE_AFTER {
                    live |= bit(i);
                }
            } else {
                self.heard_since[i] = None;
            }
        }
        let live = live & CANDIDATES;
        let heard = self.heard_station(now);
        if heard != 0 {
            self.recent = Some((heard, now));
        }
        let chain_live = self.chain & live;
        let mut event = None;
        if self.learned == 0 {
            self.state = State::Off;
        } else {
            match self.state {
                State::Off => {
                    // (Not while the list is held: what sounds then is a preview of a station.)
                    if ctx.vehicle && !ctx.list_hold && chain_live != 0 {
                        self.state = State::On;
                        self.chain_last_heard = Some(now);
                        event = Some(Event::Entered);
                    }
                }
                State::On => {
                    if !ctx.vehicle {
                        self.leave(Left::Vehicle, &mut event);
                    } else if chain_live != 0 {
                        self.chain_last_heard = Some(now);
                    } else {
                        let last = self.chain_last_heard.unwrap_or(now);
                        let gap = now.saturating_duration_since(last);
                        let asked = ctx.list_hold || ctx.input_age.is_some_and(|a| a <= gap + INPUT_WINDOW);
                        if asked {
                            self.state = State::Suspended;
                            event = Some(Event::Suspended);
                        } else {
                            // A group that started as the station's went silent: the station
                            // handed over.
                            let began = |i: usize| self.heard_since[i].is_some_and(|t| t + Duration::from_millis(500) >= last);
                            let fresh = (0..GROUPS).filter(|&i| live & bit(i) != 0 && self.chain & bit(i) == 0 && began(i)).fold(0, |m, i| m | bit(i));
                            if fresh != 0 {
                                self.chain |= fresh;
                                self.chain_last_heard = Some(now);
                                event = Some(Event::Adopted(fresh));
                            } else if gap > HANDOVER {
                                self.leave(Left::Gone, &mut event);
                            }
                        }
                    }
                }
                State::Suspended => {
                    if !ctx.vehicle {
                        self.leave(Left::Vehicle, &mut event);
                    } else if ctx.list_hold {
                        self.list_closed_at = Some(now);
                    } else if chain_live != 0 {
                        self.state = State::On;
                        self.chain_last_heard = Some(now);
                        event = Some(Event::Resumed);
                    } else {
                        let closed = *self.list_closed_at.get_or_insert(now);
                        let foreign = (0..GROUPS).any(|i| {
                            live & bit(i) != 0 && self.heard_since[i].is_some_and(|t| now.saturating_duration_since(t) >= FOREIGN_AFTER)
                        });
                        if foreign {
                            self.leave(Left::Foreign, &mut event);
                        } else if now.saturating_duration_since(closed) > RESUME_WAIT {
                            self.leave(Left::Gone, &mut event);
                        }
                    }
                }
            }
        }
        let peak = (0..GROUPS).filter(|&i| self.chain & bit(i) != 0).fold(0.0f32, |p, i| p.max(w.peak[i]));
        Decision {
            spotify: self.state == State::On,
            mute: if self.state == State::Off { 0 } else { self.chain },
            peak,
            event,
        }
    }

    fn leave(&mut self, why: Left, event: &mut Option<Event>) {
        self.state = State::Off;
        self.list_closed_at = None;
        // Another station was chosen: the hand-overs are forgotten (the groups they used will
        // be someone else's). The player only got out, or the radio fell quiet: the station
        // is the same when they are back.
        if why == Left::Foreign {
            self.chain = self.learned;
        }
        *event = Some(Event::Left(why));
    }
}

/// When the buttons that change station were last used: press or release of the d-pad's left
/// or right, or of a bumper. (The station list is the left button held; the right stick that
/// browses it is not read here, and needs not be: the list is open then.)
#[derive(Debug, Default)]
pub(crate) struct Inputs {
    held: u32,
    last: Option<Instant>,
    left_since: Option<Instant>,
}

/// The d-pad's left held this long opens the list: the title's own threshold is not known; the
/// logs show holds of 0.7 s and 1.1 s that changed nothing, so the list is taken as open from
/// this on, and only matters when the station then falls silent.
pub(crate) const LIST_AFTER: Duration = Duration::from_millis(400);

impl Inputs {
    /// One poll with the buttons down on the pads; `watched` are the buttons that change station
    /// and `left` is the list's. Returns whether the list is held open.
    pub(crate) fn step(&mut self, now: Instant, held: u32, watched: u32, left: u32) -> bool {
        if (held ^ self.held) & watched != 0 {
            self.last = Some(now);
        }
        self.held = held;
        if held & left != 0 {
            self.left_since.get_or_insert(now);
        } else {
            self.left_since = None;
        }
        let open = self.left_since.is_some_and(|t| now.saturating_duration_since(t) >= LIST_AFTER);
        if held & watched & !left != 0 || open || held & left != 0 {
            self.last = Some(now);
        }
        open
    }

    pub(crate) fn age(&self, now: Instant) -> Option<Duration> {
        self.last.map(|t| now.saturating_duration_since(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: u32 = 0x100;
    const RIGHT: u32 = 0x200;
    const WATCHED: u32 = LEFT | RIGHT | 0x400 | 0x800;

    /// Ticks of 50 ms with the groups that sound in each.
    struct Sim {
        t: Tracker,
        t0: Instant,
        ms: u64,
        input_ms: Option<u64>,
        vehicle: bool,
        hold: bool,
    }

    impl Sim {
        fn new(learned: u64) -> Self {
            Sim { t: Tracker::new(learned), t0: Instant::now(), ms: 0, input_ms: None, vehicle: true, hold: false }
        }

        fn now(&self) -> Instant {
            self.t0 + Duration::from_millis(self.ms)
        }

        /// `seconds` of ticks with `groups` sounding; the last decision, and the events seen.
        fn run(&mut self, seconds: f32, groups: &[usize]) -> (Decision, Vec<Event>) {
            let mut w = Window::default();
            for &g in groups {
                w.peak[g] = 0.05;
                w.frames[g] = 9;
            }
            let mut events = Vec::new();
            let mut last = None;
            for _ in 0..(seconds * 20.0) as u32 {
                self.ms += 50;
                let ctx = Context {
                    vehicle: self.vehicle,
                    list_hold: self.hold,
                    input_age: self.input_ms.map(|t| Duration::from_millis(self.ms - t)),
                };
                let d = self.t.step(self.now(), &w, ctx);
                events.extend(d.event);
                last = Some(d);
            }
            (last.unwrap(), events)
        }

        fn input(&mut self) {
            self.input_ms = Some(self.ms);
        }
    }

    #[test]
    fn nothing_learned_means_nothing_happens() {
        let mut s = Sim::new(0);
        let (d, e) = s.run(5.0, &[22, 24]);
        assert_eq!((d.spotify, d.mute), (false, 0));
        assert!(e.is_empty());
    }

    #[test]
    fn the_station_starts_when_its_group_sounds_in_a_vehicle_and_not_on_foot() {
        let mut s = Sim::new(bit(24));
        s.vehicle = false;
        assert!(!s.run(3.0, &[24]).0.spotify);
        s.vehicle = true;
        let (d, e) = s.run(1.0, &[24]);
        assert!(d.spotify);
        assert_eq!(d.mute, bit(24));
        assert_eq!(e, vec![Event::Entered]);
        // Another station's group is not it.
        let mut s = Sim::new(bit(24));
        assert!(!s.run(3.0, &[22]).0.spotify);
    }

    #[test]
    fn the_baseline_groups_are_never_a_station() {
        // Group 12 (in-vehicle ambience) and 63 (the pad's haptics) sound all the time in a car.
        let mut s = Sim::new(bit(12) | bit(63) | bit(24));
        assert_eq!(s.t.learned(), bit(24), "only the groups a station can be are kept");
        assert!(!s.run(3.0, &[0, 1, 2, 12, 63]).0.spotify);
        assert_eq!(parse_mask("12"), None);
        assert_eq!(parse_mask("24,26"), Some(bit(24) | bit(26)));
        assert_eq!(parse_mask(" 16 17;18 "), Some(bit(16) | bit(17) | bit(18)));
        assert_eq!(parse_mask("24,x"), None);
        assert_eq!(parse_mask(""), None);
        assert_eq!(mask_text(bit(16) | bit(18)), "16,18");
    }

    #[test]
    fn getting_out_stops_it_and_getting_back_in_starts_it_again() {
        let mut s = Sim::new(bit(24));
        s.run(2.0, &[24]);
        s.vehicle = false;
        let (d, e) = s.run(1.0, &[24]);
        assert!(!d.spotify);
        assert_eq!(d.mute, 0, "the game's own radio is heard again");
        assert_eq!(e, vec![Event::Left(Left::Vehicle)]);
        s.vehicle = true;
        assert!(s.run(1.0, &[24]).0.spotify);
    }

    #[test]
    fn a_station_that_hands_over_by_itself_stays_the_station() {
        // The log of the second session: group 19, 17 s later 22, 15 s later 24, no input.
        let mut s = Sim::new(bit(19));
        assert!(s.run(2.0, &[19]).0.spotify);
        let (d, e) = s.run(0.2, &[]);
        assert!(d.spotify, "a short silence is not the end");
        assert!(e.is_empty());
        let (d, e) = s.run(1.0, &[22]);
        assert!(d.spotify);
        assert_eq!(e, vec![Event::Adopted(bit(22))]);
        assert_eq!(d.mute, bit(19) | bit(22), "the new group is silenced too");
        let (d, _) = s.run(3.0, &[24]);
        assert!(d.spotify);
        assert_eq!(s.t.chain(), bit(19) | bit(22) | bit(24));
        // It handed over while the first group still sounded a moment (a crossfade).
        let (d, e) = s.run(1.0, &[24, 26]);
        assert!(d.spotify && e.is_empty(), "a group beside the station is nothing");
    }

    #[test]
    fn a_group_that_follows_a_station_input_is_another_station() {
        // The log of the first session: the d-pad's right, group 22 gone, 24 in.
        let mut s = Sim::new(bit(22));
        assert!(s.run(2.0, &[22]).0.spotify);
        s.input();
        let (d, e) = s.run(1.0, &[22, 24]);
        assert!(d.spotify, "the old station still sounds while the new one comes in");
        assert!(e.is_empty());
        // The old station is gone, a new group is there after a station input: it is not the same.
        let (d, e) = s.run(3.0, &[24]);
        assert_eq!(e, vec![Event::Suspended, Event::Left(Left::Foreign)]);
        assert_eq!((d.spotify, d.mute), (false, 0));
        assert_eq!(s.t.chain(), bit(22), "back to what was learned");
        // And the station is not 24 even when its group sounds on.
        assert!(!s.run(5.0, &[24]).0.spotify);
    }

    #[test]
    fn the_list_silences_the_station_and_the_same_station_comes_back() {
        // The log: LEFT held 7 s, group 24 gone after a second, back a second after the release.
        let mut s = Sim::new(bit(24));
        s.run(2.0, &[24]);
        s.hold = true;
        s.input();
        s.run(1.0, &[24]);
        let (d, e) = s.run(1.0, &[]);
        assert_eq!(e, vec![Event::Suspended]);
        assert!(!d.spotify && d.mute == bit(24), "silenced still: it is the station's turn to come back");
        s.run(3.0, &[]);
        s.hold = false;
        s.input();
        let (d, e) = s.run(1.2, &[24]);
        assert!(d.spotify);
        assert_eq!(e, vec![Event::Resumed]);
        assert!(s.t.selected() && s.t.playing());
    }

    #[test]
    fn a_new_station_chosen_in_the_list_ends_it_and_a_click_sound_does_not() {
        let mut s = Sim::new(bit(24));
        s.run(2.0, &[24]);
        s.hold = true;
        s.input();
        s.run(2.0, &[]);
        s.hold = false;
        s.input();
        // A one-second pair of groups (the list's click) is not a station.
        let (d, e) = s.run(1.0, &[27, 28]);
        assert!(e.is_empty() && !d.spotify);
        assert!(s.t.selected());
        let (d, e) = s.run(2.5, &[19]);
        assert_eq!(e, vec![Event::Left(Left::Foreign)]);
        assert!(!d.spotify);
    }

    #[test]
    fn a_radio_that_does_not_come_back_is_given_up_and_comes_back_on_its_own() {
        let mut s = Sim::new(bit(24));
        s.run(2.0, &[24]);
        s.hold = true;
        s.input();
        s.run(2.0, &[]);
        s.hold = false;
        let (d, e) = s.run(4.0, &[]);
        assert_eq!(e, vec![Event::Left(Left::Gone)]);
        assert!(!d.spotify);
        assert_eq!(s.t.chain(), bit(24));
        assert!(s.run(1.0, &[24]).0.spotify, "the station is chosen again");
        // The radio falling silent with no input at all is the same.
        let (d, e) = s.run(3.0, &[]);
        assert_eq!(e, vec![Event::Left(Left::Gone)]);
        assert!(!d.spotify);
    }

    #[test]
    fn a_station_previewed_in_the_open_list_is_not_entered_until_the_list_closes() {
        // The log: LEFT held, the group of another station sounds a second in the list.
        let mut s = Sim::new(bit(19));
        s.hold = true;
        s.input();
        let (d, e) = s.run(1.5, &[19]);
        assert!(!d.spotify && e.is_empty());
        s.hold = false;
        s.input();
        let (d, e) = s.run(1.0, &[19]);
        assert!(d.spotify);
        assert_eq!(e, vec![Event::Entered]);
    }

    #[test]
    fn a_pair_of_clicks_beside_the_station_changes_nothing() {
        let mut s = Sim::new(bit(24));
        s.run(2.0, &[24]);
        let (d, e) = s.run(1.2, &[24, 29, 30]);
        assert!(d.spotify && e.is_empty());
        let (d, e) = s.run(1.0, &[24]);
        assert!(d.spotify && e.is_empty());
    }

    #[test]
    fn learning_takes_the_oldest_group_and_those_that_started_with_it() {
        let mut s = Sim::new(0);
        // The vehicle's ambience, the haptics and a station of three groups at once.
        s.run(2.0, &[1, 12, 16, 17, 18, 63]);
        // Another source starts later and is louder: not the station.
        let mut w = Window::default();
        for g in [1, 12, 16, 17, 18, 38, 63] {
            w.peak[g] = 0.2;
            w.frames[g] = 9;
        }
        for _ in 0..40 {
            s.ms += 50;
            s.t.step(s.now(), &w, Context { vehicle: true, ..Context::default() });
        }
        let learned = s.t.learn(s.now());
        assert_eq!(learned, Some(bit(16) | bit(17) | bit(18)));
        assert_eq!(s.t.chain(), bit(16) | bit(17) | bit(18));
        // It takes hold at the next tick.
        let (d, e) = s.run(0.5, &[16, 17, 18]);
        assert!(d.spotify);
        assert_eq!(e, vec![Event::Entered]);
    }

    #[test]
    fn the_station_heard_just_before_is_learned_though_it_has_stopped() {
        // The log: LB held in a vehicle, the music stops at once, the key comes a second later.
        let mut s = Sim::new(0);
        s.run(5.0, &[1, 12, 16, 63]);
        s.run(1.0, &[1, 12, 63]);
        assert_eq!(s.t.learn(s.now()), Some(bit(16)));
        assert_eq!(s.t.chain(), bit(16));
        // It starts as soon as the station is back.
        let (d, e) = s.run(0.5, &[16]);
        assert!(d.spotify && e == vec![Event::Entered]);
        // Too long ago: nothing.
        let mut s = Sim::new(0);
        s.run(5.0, &[16]);
        s.run(4.0, &[]);
        assert_eq!(s.t.learn(s.now()), None);
    }

    #[test]
    fn nothing_is_learned_from_a_silent_or_a_brand_new_radio() {
        let mut s = Sim::new(0);
        s.run(3.0, &[1, 12, 63]);
        assert_eq!(s.t.learn(s.now()), None);
        s.run(0.5, &[1, 12, 22, 63]);
        assert_eq!(s.t.learn(s.now()), None, "a group that has just started is not yet a station");
    }

    #[test]
    fn the_inputs_say_when_a_station_button_was_last_used_and_when_the_list_is_open() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut i = Inputs::default();
        assert_eq!(i.age(at(0)), None);
        // Other buttons are not station inputs.
        assert!(!i.step(at(0), 0x4, WATCHED, LEFT));
        assert_eq!(i.age(at(10)), None);
        // A bumper: pressed, then let go.
        assert!(!i.step(at(100), 0x400, WATCHED, LEFT));
        assert!(!i.step(at(200), 0, WATCHED, LEFT));
        assert_eq!(i.age(at(1200)), Some(Duration::from_millis(1000)));
        // The left button held: open after 0.4 s, and the input is as recent as the hold lasts.
        assert!(!i.step(at(2000), LEFT, WATCHED, LEFT));
        assert!(!i.step(at(2300), LEFT, WATCHED, LEFT));
        assert!(i.step(at(2400), LEFT, WATCHED, LEFT));
        assert!(i.step(at(5000), LEFT, WATCHED, LEFT));
        assert_eq!(i.age(at(5000)), Some(Duration::ZERO));
        assert!(!i.step(at(5100), 0, WATCHED, LEFT));
        assert_eq!(i.age(at(5600)), Some(Duration::from_millis(500)));
    }

    /// Replays a real probe log through the tracker and prints what it would have done:
    /// `LARP_REPLAY_LOG=<play.log> LARP_REPLAY_STATION=19 cargo test -p larp-hle replay_a_probe_log
    /// -- --ignored --nocapture`. The log is cut to `radio probe:` lines, colour codes removed,
    /// whole-second mixer lines turned into 50 ms ticks.
    #[test]
    #[ignore = "needs a probe log"]
    fn replay_a_probe_log() {
        let path = std::env::var("LARP_REPLAY_LOG").expect("LARP_REPLAY_LOG");
        // Either the groups to follow from the start, or `learn:HH:MM:SS.mmm`: the learning key
        // pressed at that time (`LARP_REPLAY_STATION`).
        let spec = std::env::var("LARP_REPLAY_STATION").expect("LARP_REPLAY_STATION");
        let learn_at: Option<u64> = spec.strip_prefix("learn:").map(|t| {
            let p: Vec<u64> = t.split([':', '.']).map(|x| x.parse().unwrap()).collect();
            ((p[0] * 60 + p[1]) * 60 + p[2]) * 1000 + p[3]
        });
        let learned = if learn_at.is_some() { 0 } else { parse_mask(&spec).expect("groups") };
        let raw = std::fs::read_to_string(path).unwrap();
        // (time of day in ms, message) of the `radio probe:` lines.
        let mut lines: Vec<(u64, String)> = Vec::new();
        for l in raw.lines() {
            let mut clean = String::new();
            let mut skip = false;
            for c in l.chars() {
                match (skip, c) {
                    (false, '\u{1b}') => skip = true,
                    (true, 'm') => skip = false,
                    (false, c) => clean.push(c),
                    _ => {}
                }
            }
            let Some((head, msg)) = clean.split_once("radio probe: ") else { continue };
            let time = head.split('T').nth(1).unwrap_or("").split('Z').next().unwrap_or("");
            let p: Vec<&str> = time.split([':', '.']).collect();
            if p.len() < 4 {
                continue;
            }
            let n = |i: usize| p[i].parse::<u64>().unwrap_or(0);
            let millis: u64 = p[3].chars().take(3).collect::<String>().parse().unwrap_or(0);
            lines.push((((n(0) * 60 + n(1)) * 60 + n(2)) * 1000 + millis, msg.to_owned()));
        }
        let (start, end) = (lines.first().unwrap().0, lines.last().unwrap().0);
        let mut mixer: Vec<(u64, Vec<(usize, f32, u16)>)> = Vec::new();
        for (t, m) in &lines {
            if let Some(rest) = m.strip_prefix("mixer (") {
                let body = rest.split_once(") ").unwrap().1;
                let mut groups = Vec::new();
                if body != "all silent" {
                    for g in body.split(", ") {
                        // g24 -13 dB (188 fr)
                        let mut it = g.split([' ', '(']).filter(|x| !x.is_empty());
                        let index: usize = it.next().unwrap()[1..].parse().unwrap();
                        let db: f32 = it.next().unwrap().parse().unwrap();
                        it.next();
                        let frames: u32 = it.next().unwrap().parse().unwrap();
                        groups.push((index, 10f32.powf(db / 20.0), (frames / 20).min(9) as u16));
                    }
                }
                mixer.push((*t, groups));
            }
        }
        let t0 = Instant::now();
        let mut tracker = Tracker::new(learned);
        let (mut vehicle, mut held, mut last_input): (bool, u32, Option<u64>) = (false, 0, None);
        let mut inputs = Inputs::default();
        let mut e = 0;
        let (mut on_ms, mut total_vehicle_ms) = (0u64, 0u64);
        let mut was_on = false;
        let mut t = start;
        while t <= end {
            while e < lines.len() && lines[e].0 <= t {
                let m = &lines[e].1;
                if let Some(rest) = m.strip_prefix("seat ") {
                    vehicle = !rest.trim_end().ends_with("None");
                } else if let Some(rest) = m.strip_prefix("pad ") {
                    let mut it = rest.split(' ');
                    let (name, what) = (it.next().unwrap(), it.next().unwrap_or(""));
                    let bit = match name {
                        "LEFT" => LEFT,
                        "RIGHT" => RIGHT,
                        "LB" => 0x400,
                        "RB" => 0x800,
                        _ => 0,
                    };
                    if what == "down" {
                        held |= bit;
                        if bit != 0 {
                            last_input = Some(t);
                        }
                    } else if what == "up" {
                        held &= !bit;
                        if bit != 0 {
                            last_input = Some(t);
                        }
                    }
                }
                e += 1;
            }
            let mut w = Window::default();
            if let Some((_, groups)) = mixer.iter().find(|(mt, _)| *mt >= t && *mt - t < 1100) {
                for &(i, peak, frames) in groups {
                    w.peak[i] = peak;
                    w.frames[i] = frames;
                }
            }
            let now = t0 + Duration::from_millis(t - start);
            if learn_at.is_some_and(|l| t >= l) && tracker.learned() == 0 {
                println!("learning key at {t}: {:?}", tracker.learn(now).map(mask_text));
            }
            let list_hold = inputs.step(now, held, WATCHED, LEFT);
            let ctx = Context { vehicle, list_hold, input_age: last_input.map(|l| Duration::from_millis(t - l)) };
            let d = tracker.step(now, &w, ctx);
            if let Some(ev) = d.event {
                let s = (t / 1000) % 86400;
                println!("{:02}:{:02}:{:02}.{:03} {ev:?} chain [{}] spotify={}", s / 3600, s / 60 % 60, s % 60, t % 1000, mask_text(tracker.chain()), d.spotify);
            }
            if d.spotify {
                on_ms += 50;
            }
            if vehicle {
                total_vehicle_ms += 50;
            }
            was_on = d.spotify;
            t += 50;
        }
        println!("Spotify would play {:.0} s of {:.0} s in a vehicle (ends {})", on_ms as f32 / 1000.0, total_vehicle_ms as f32 / 1000.0, if was_on { "playing" } else { "stopped" });
    }
}

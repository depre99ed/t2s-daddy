//! The music's reconciliation: what the player really does against what the radio wants of it.
//! A play or a skip can be lost (the app was not ready, took the track change as a pause, the
//! window lost and found the focus), so the control thread looks at the real state when the wanted
//! one changes and about once a second while the music must play, and asks again if they differ.
//! Pure: it is given the clock and the player's state, it returns what to do.

use std::time::{Duration, Instant};

/// The least time between two attempts (and the look after a play that was just asked).
pub(crate) const RETRY: Duration = Duration::from_millis(1000);
/// After a track skip the player gets this long to carry on before it is looked at.
pub(crate) const SKIP_LOOK: Duration = Duration::from_millis(400);
/// A pause is enforced only this long after it was wanted (the player of the user's own may be
/// used by them meanwhile).
pub(crate) const PAUSE_WINDOW: Duration = Duration::from_millis(3000);

/// What the music is meant to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    /// In a vehicle in play with the mode on: playing.
    Play,
    /// Fading out: nothing is enforced (the fade is the volume thread's).
    Fading,
    /// The fade is over: paused.
    Pause,
}

/// What to ask the player, and why (the probe's reason).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Play(&'static str),
    Pause(&'static str),
}

#[derive(Debug)]
pub(crate) struct Reconciler {
    want: Want,
    since: Instant,
    reason: &'static str,
    /// When the player was last asked (or the look is due from).
    last: Option<Instant>,
}

impl Reconciler {
    pub(crate) fn new(now: Instant) -> Self {
        Reconciler { want: Want::Pause, since: now, reason: "start", last: None }
    }

    /// The wanted state changes (the command to the player was just sent): the player is looked
    /// at one [`RETRY`] later, then each second while it must play.
    pub(crate) fn set(&mut self, now: Instant, want: Want, reason: &'static str) {
        self.want = want;
        self.since = now;
        self.reason = reason;
        self.last = Some(now);
    }

    /// A track skip was sent: look soon, and play if it must and does not.
    pub(crate) fn skipped(&mut self, now: Instant) {
        if self.want == Want::Play {
            self.reason = "play after skip";
            self.last = Some(now + SKIP_LOOK - RETRY);
        }
    }

    /// How long until the next look; `None`: nothing to watch (the thread may sleep for good).
    pub(crate) fn due(&self, now: Instant) -> Option<Duration> {
        let last = self.last.unwrap_or(now);
        let at = match self.want {
            Want::Play => last + RETRY,
            Want::Pause if now < self.since + PAUSE_WINDOW => last + RETRY,
            _ => return None,
        };
        Some(at.saturating_duration_since(now))
    }

    /// One look at the player (`playing`: `None` when it cannot be read). What to ask of it now.
    pub(crate) fn step(&mut self, now: Instant, playing: Option<bool>) -> Option<Action> {
        if self.due(now)? > Duration::ZERO {
            return None;
        }
        self.last = Some(now);
        match (self.want, playing?) {
            (Want::Play, false) => {
                let reason = self.reason;
                self.reason = "retry";
                Some(Action::Play(reason))
            }
            (Want::Play, true) => {
                self.reason = "player stopped";
                None
            }
            (Want::Pause, true) => Some(Action::Pause("keep paused")),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn coming_back_to_the_game_plays_again_until_the_player_plays() {
        let t0 = Instant::now();
        let mut r = Reconciler::new(t0);
        r.set(t0, Want::Play, "resume after focus");
        // Just asked: not looked at before a second.
        assert_eq!(r.step(at(t0, 300), Some(false)), None);
        // The player did not play: asked again, with the reason.
        assert_eq!(r.step(at(t0, 1000), Some(false)), Some(Action::Play("resume after focus")));
        // Not spammed: the next try is a second later.
        assert_eq!(r.step(at(t0, 1500), Some(false)), None);
        assert_eq!(r.step(at(t0, 2000), Some(false)), Some(Action::Play("retry")));
        // It plays: nothing to do, and a later stop is caught.
        assert_eq!(r.step(at(t0, 3000), Some(true)), None);
        assert_eq!(r.step(at(t0, 4000), Some(false)), Some(Action::Play("player stopped")));
    }

    #[test]
    fn a_skip_while_the_music_must_play_plays_after_it() {
        let t0 = Instant::now();
        let mut r = Reconciler::new(t0);
        r.set(t0, Want::Play, "enter vehicle");
        assert_eq!(r.step(at(t0, 1000), Some(true)), None);
        r.skipped(at(t0, 5000));
        assert_eq!(r.step(at(t0, 5200), Some(false)), None, "the player is given a moment");
        assert_eq!(r.step(at(t0, 5400), Some(false)), Some(Action::Play("play after skip")));
        assert_eq!(r.step(at(t0, 6400), Some(true)), None);
    }

    #[test]
    fn a_skip_while_paused_or_fading_stays_paused() {
        let t0 = Instant::now();
        let mut r = Reconciler::new(t0);
        r.set(t0, Want::Pause, "paused: menu");
        r.skipped(at(t0, 10_000));
        for ms in [10_400, 11_400, 20_000] {
            assert_eq!(r.step(at(t0, ms), Some(false)), None);
        }
        r.set(at(t0, 30_000), Want::Fading, "fade");
        r.skipped(at(t0, 30_100));
        assert_eq!(r.step(at(t0, 31_500), Some(false)), None);
        assert_eq!(r.due(at(t0, 31_500)), None);
    }

    #[test]
    fn a_player_that_plays_when_it_must_not_is_paused_for_a_moment_only() {
        let t0 = Instant::now();
        let mut r = Reconciler::new(t0);
        r.set(t0, Want::Pause, "paused");
        assert_eq!(r.step(at(t0, 1000), Some(true)), Some(Action::Pause("keep paused")));
        // Past the window the user's own listening is left alone.
        assert_eq!(r.step(at(t0, 3500), Some(true)), None);
        assert_eq!(r.due(at(t0, 3500)), None);
    }

    #[test]
    fn an_unreadable_player_is_left_alone() {
        let t0 = Instant::now();
        let mut r = Reconciler::new(t0);
        r.set(t0, Want::Play, "x");
        assert_eq!(r.step(at(t0, 2000), None), None);
    }
}

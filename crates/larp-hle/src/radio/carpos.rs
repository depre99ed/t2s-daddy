//! Where the car is, for the music heard from it once the player is out (`cabin.rs`).
//!
//! The title keeps its entities' position in each entity, at a place this runner does not know for
//! this build. While the player drives, the camera follows the car: the triple of floats in the
//! vehicle's entity that stays within a few metres of the camera and moves as the camera moves is
//! where the car is. [`Finder`] watches the first 1 KiB of the vehicle's entity at the radio's
//! tick and settles on such a triple after a few seconds of driving; from then on the car's
//! position is read there while the player is in it, and the last one is where the car was left.
//! Pure: it is given the floats and the camera.

/// The floats of the entity looked at (1 KiB).
pub(crate) const FLOATS: usize = 256;
/// A triple this close to the camera follows it (a car's follow camera is a few metres away).
const NEAR_M: f32 = 15.0;
/// The camera must have moved this much since the last look for the look to count.
const MOVED_M: f32 = 0.5;
/// Looks with the camera moving before a triple is chosen, and how many of them it must follow.
const LOOKS: u32 = 40;
const FOLLOWED: f32 = 0.85;
/// The triple that is the car moves as the camera does: the difference of their moves is at most
/// this share of the camera's move, plus this many metres (the camera lags on its springs).
const SLACK_SHARE: f32 = 0.5;
const SLACK_M: f32 = 0.3;

#[derive(Clone, Copy, Debug, Default)]
struct Candidate {
    last: Option<[f32; 3]>,
    /// Looks it was near the camera, and those it moved as the camera did.
    near: u32,
    followed: u32,
}

/// The search of the position's place in the vehicle's entity.
#[derive(Debug)]
pub(crate) struct Finder {
    candidates: Vec<Candidate>,
    camera: Option<[f32; 3]>,
    looks: u32,
    found: Option<usize>,
}

impl Default for Finder {
    fn default() -> Self {
        Finder { candidates: vec![Candidate::default(); FLOATS - 2], camera: None, looks: 0, found: None }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn triple(floats: &[f32], i: usize) -> Option<[f32; 3]> {
    let v = [*floats.get(i)?, *floats.get(i + 1)?, *floats.get(i + 2)?];
    v.iter().all(|x| x.is_finite() && x.abs() < 1.0e6).then_some(v)
}

impl Finder {
    /// The float index of the car's position in the entity, once found.
    pub(crate) fn found(&self) -> Option<usize> {
        self.found
    }

    /// How the search goes, for the log: looks with the camera moving, and the three triples that
    /// followed it best (`+offset near/followed`).
    pub(crate) fn report(&self) -> String {
        let mut best: Vec<(usize, &Candidate)> = self.candidates.iter().enumerate().collect();
        best.sort_by(|a, b| b.1.followed.cmp(&a.1.followed).then(b.1.near.cmp(&a.1.near)));
        let top: Vec<String> = best.iter().take(3).map(|(i, c)| format!("+{:#x} {}/{}", 4 * i, c.near, c.followed)).collect();
        format!("{} looks with the camera moving, best {}", self.looks, top.join(", "))
    }

    /// The car's position in these floats of its entity, once its place is found.
    pub(crate) fn position(&self, floats: &[f32]) -> Option<[f32; 3]> {
        triple(floats, self.found?)
    }

    /// One look at the vehicle's floats with the camera where it is (the player in the car).
    /// `Some(index)` the first time the place is found.
    pub(crate) fn look(&mut self, floats: &[f32], camera: [f32; 3]) -> Option<usize> {
        if self.found.is_some() {
            return None;
        }
        let moved = self.camera.map(|c| sub(camera, c));
        let counts = moved.is_some_and(|m| length(m) >= MOVED_M);
        if self.camera.is_none() || counts {
            self.camera = Some(camera);
        }
        if counts {
            self.looks += 1;
        }
        for (i, c) in self.candidates.iter_mut().enumerate() {
            let Some(v) = triple(floats, i) else {
                c.last = None;
                continue;
            };
            if counts {
                let near = length(sub(v, camera)) < NEAR_M;
                c.near += u32::from(near);
                if let (true, Some(last), Some(m)) = (near, c.last, moved) {
                    let mine = sub(v, last);
                    if length(sub(mine, m)) <= SLACK_SHARE * length(m) + SLACK_M {
                        c.followed += 1;
                    }
                }
                c.last = Some(v);
            } else if c.last.is_none() {
                c.last = Some(v);
            }
        }
        if self.looks < LOOKS {
            return None;
        }
        let need = (FOLLOWED * self.looks as f32) as u32;
        // The best follower; the first such in the entity on a tie.
        let best = self
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.near >= need && c.followed >= need)
            .max_by(|a, b| a.1.followed.cmp(&b.1.followed).then(b.0.cmp(&a.0)))
            .map(|(i, _)| i);
        if best.is_some() {
            self.found = best;
            return best;
        }
        if self.looks > 4 * LOOKS {
            // Nothing follows: start again (a vehicle of another kind, a teleport...).
            *self = Finder::default();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entity whose position is at float 36, with a velocity at 12, a constant at 20 and noise.
    fn entity(at: [f32; 3], step: [f32; 3], seed: u32) -> Vec<f32> {
        let mut f = vec![0.0f32; FLOATS];
        for (i, v) in f.iter_mut().enumerate() {
            *v = ((i as u32).wrapping_mul(2_654_435_761).wrapping_add(seed) % 1000) as f32 / 7.0;
        }
        f[12..15].copy_from_slice(&step.map(|s| s * 20.0));
        f[20..23].copy_from_slice(&[1.0, 0.0, 0.0]);
        f[36..39].copy_from_slice(&at);
        f
    }

    #[test]
    fn the_position_is_found_while_driving_and_read_back() {
        let mut finder = Finder::default();
        let mut found = None;
        let start = [1200.0, -340.0, 31.0];
        for t in 0..200u32 {
            // The car drives along x at about 15 m/s (0.75 m a look), turning slowly.
            let a = t as f32 * 0.02;
            let at = [start[0] + 0.75 * t as f32 * a.cos(), start[1] + 0.75 * t as f32 * a.sin(), start[2]];
            // The camera 6 m behind, lagging a little.
            let camera = [at[0] - 6.0 * a.cos() + 0.2 * (t as f32).sin(), at[1] - 6.0 * a.sin(), at[2] + 2.0];
            if let Some(i) = finder.look(&entity(at, [0.75, 0.0, 0.0], t), camera) {
                found = Some((i, t));
            }
        }
        let (i, t) = found.expect("found");
        assert_eq!(i, 36);
        assert!(t < 60, "after {t} looks");
        let f = entity([5.0, 6.0, 7.0], [0.0; 3], 3);
        assert_eq!(finder.position(&f), Some([5.0, 6.0, 7.0]));
    }

    #[test]
    fn standing_still_finds_nothing() {
        let mut finder = Finder::default();
        for t in 0..300 {
            assert_eq!(finder.look(&entity([10.0, 10.0, 0.0], [0.0; 3], t), [4.0, 10.0, 2.0]), None);
        }
        assert_eq!(finder.found(), None);
    }
}

//! Where the car is, for the music heard from it once the player is out (`cabin.rs`).
//!
//! The title keeps its entities' position at a place this runner does not know for this build:
//! in the entity, or in an object of its own that the entity points at. While the player drives,
//! the camera follows the car: the triple of floats that stays within a few metres of the camera
//! and moves as the camera moves is where the car is. [`Finder`] watches the first 1 KiB of the
//! vehicle's entity and of each readable object its first words point at (the *sources*: source 0
//! is the entity, source `1 + j` the object behind its word `j`), at the radio's tick, and settles
//! on such a triple after a few seconds of driving; from then on the car's position is read there
//! while the player is in it, and the last one is where the car was left. Pure: it is given the
//! floats and the camera.

/// The floats of each source looked at (1 KiB), and the entity's words followed.
pub(crate) const FLOATS: usize = 256;
pub(crate) const LINKS: usize = 64;
/// The sources: the entity, then the object behind each of its first [`LINKS`] words.
pub(crate) const SOURCES: usize = 1 + LINKS;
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
const PER_SOURCE: usize = FLOATS - 2;

#[derive(Clone, Copy, Debug, Default)]
struct Candidate {
    last: Option<[f32; 3]>,
    /// Looks it was near the camera, and those it moved as the camera did.
    near: u32,
    followed: u32,
}

/// The search of the position's place: a source and the index of its first float.
#[derive(Debug)]
pub(crate) struct Finder {
    candidates: Vec<Candidate>,
    camera: Option<[f32; 3]>,
    looks: u32,
    found: Option<(usize, usize)>,
    /// For the log: the closest triple to the camera at the last look (metres), and the camera.
    nearest_m: f32,
}

impl Default for Finder {
    fn default() -> Self {
        Finder {
            candidates: vec![Candidate::default(); SOURCES * PER_SOURCE],
            camera: None,
            looks: 0,
            found: None,
            nearest_m: f32::INFINITY,
        }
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

/// Where a place is, for the log: `+0x90` in the entity, `[+0x18]+0x30` behind a word of it.
fn name(source: usize, index: usize) -> String {
    if source == 0 { format!("+{:#x}", 4 * index) } else { format!("[+{:#x}]+{:#x}", 8 * (source - 1), 4 * index) }
}

impl Finder {
    /// The place of the car's position, once found, for the log.
    pub(crate) fn found_name(&self) -> Option<String> {
        self.found.map(|(s, i)| name(s, i))
    }

    pub(crate) fn found(&self) -> bool {
        self.found.is_some()
    }

    /// Whether the objects the entity points at must still be read (not once the position is
    /// known to be in the entity itself).
    pub(crate) fn needs_links(&self) -> bool {
        self.found.is_none_or(|(s, _)| s != 0)
    }

    /// How the search goes, for the log: looks with the camera moving, the closest triple to the
    /// camera at the last look, and the three triples that followed it best.
    pub(crate) fn report(&self) -> String {
        let mut best: Vec<(usize, &Candidate)> = self.candidates.iter().enumerate().collect();
        best.sort_by(|a, b| b.1.followed.cmp(&a.1.followed).then(b.1.near.cmp(&a.1.near)));
        let top: Vec<String> =
            best.iter().take(3).map(|(k, c)| format!("{} {}/{}", name(k / PER_SOURCE, k % PER_SOURCE), c.near, c.followed)).collect();
        let camera = self.camera.map_or("?".to_owned(), |c| format!("({:.0}, {:.0}, {:.0})", c[0], c[1], c[2]));
        format!("{} looks with the camera moving, camera at {camera}, closest triple {:.1} m, best {}", self.looks, self.nearest_m, top.join(", "))
    }

    /// The car's position in these sources, once its place is found.
    pub(crate) fn position(&self, sources: &[Option<&[f32]>]) -> Option<[f32; 3]> {
        let (s, i) = self.found?;
        triple(sources.get(s).copied().flatten()?, i)
    }

    /// One look at the sources (index 0: the entity; `None`: not readable now) with the camera where
    /// it is (the player in the car). `true` the first time the place is found.
    pub(crate) fn look(&mut self, sources: &[Option<&[f32]>], camera: [f32; 3]) -> bool {
        if self.found.is_some() {
            return false;
        }
        let moved = self.camera.map(|c| sub(camera, c));
        let counts = moved.is_some_and(|m| length(m) >= MOVED_M);
        if self.camera.is_none() || counts {
            self.camera = Some(camera);
        }
        if counts {
            self.looks += 1;
        }
        let mut nearest = f32::INFINITY;
        for (s, slots) in self.candidates.chunks_mut(PER_SOURCE).enumerate() {
            let floats = sources.get(s).copied().flatten();
            for (i, c) in slots.iter_mut().enumerate() {
                let Some(v) = floats.and_then(|f| triple(f, i)) else {
                    c.last = None;
                    continue;
                };
                let d = length(sub(v, camera));
                nearest = nearest.min(d);
                if counts {
                    let near = d < NEAR_M;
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
        }
        self.nearest_m = nearest;
        if self.looks < LOOKS {
            return false;
        }
        let need = (FOLLOWED * self.looks as f32) as u32;
        // The best follower; the entity's own before a linked object's, and the first on a tie.
        let best = self
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.near >= need && c.followed >= need)
            .max_by(|a, b| a.1.followed.cmp(&b.1.followed).then(b.0.cmp(&a.0)))
            .map(|(k, _)| (k / PER_SOURCE, k % PER_SOURCE));
        if best.is_some() {
            self.found = best;
            return true;
        }
        if self.looks > 4 * LOOKS {
            // Nothing follows: start again (a vehicle of another kind, a teleport...).
            *self = Finder::default();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block of noise with `at` at float `index` (and a velocity at 12, a constant at 20).
    fn block(at: Option<([f32; 3], usize)>, step: [f32; 3], seed: u32) -> Vec<f32> {
        let mut f = vec![0.0f32; FLOATS];
        for (i, v) in f.iter_mut().enumerate() {
            *v = ((i as u32).wrapping_mul(2_654_435_761).wrapping_add(seed) % 1000) as f32 / 7.0;
        }
        f[12..15].copy_from_slice(&step.map(|s| s * 20.0));
        f[20..23].copy_from_slice(&[1.0, 0.0, 0.0]);
        if let Some((at, i)) = at {
            f[i..i + 3].copy_from_slice(&at);
        }
        f
    }

    fn drive(position_in: usize, index: usize) -> (Finder, Option<u32>) {
        let mut finder = Finder::default();
        let mut found = None;
        let start = [1200.0, -340.0, 31.0];
        for t in 0..200u32 {
            let a = t as f32 * 0.02;
            let at = [start[0] + 0.75 * t as f32 * a.cos(), start[1] + 0.75 * t as f32 * a.sin(), start[2]];
            let camera = [at[0] - 6.0 * a.cos() + 0.2 * (t as f32).sin(), at[1] - 6.0 * a.sin(), at[2] + 2.0];
            let blocks: Vec<Vec<f32>> = (0..4)
                .map(|s| block(if s == position_in { Some((at, index)) } else { None }, [0.75, 0.0, 0.0], t + 100 * s as u32))
                .collect();
            let sources: Vec<Option<&[f32]>> = vec![Some(&blocks[0]), None, Some(&blocks[1]), Some(&blocks[2]), Some(&blocks[3])];
            if finder.look(&sources, camera) && found.is_none() {
                found = Some(t);
            }
        }
        (finder, found)
    }

    #[test]
    fn the_position_is_found_in_the_entity_while_driving() {
        let (finder, t) = drive(0, 36);
        assert!(t.expect("found") < 60);
        assert_eq!(finder.found_name().as_deref(), Some("+0x90"));
    }

    #[test]
    fn the_position_is_found_behind_a_pointer_and_read_back() {
        // Block 2 is source 3: the object behind the entity's word 2 (+0x10).
        let (finder, t) = drive(2, 12 + 32);
        assert!(t.is_some());
        assert_eq!(finder.found_name().as_deref(), Some("[+0x10]+0xb0"));
        let mut b = vec![0.0f32; FLOATS];
        b[44..47].copy_from_slice(&[5.0, 6.0, 7.0]);
        assert_eq!(finder.position(&[None, None, None, Some(&b)]), Some([5.0, 6.0, 7.0]));
        assert_eq!(finder.position(&[None]), None);
    }

    #[test]
    fn standing_still_finds_nothing() {
        let mut finder = Finder::default();
        let b = block(Some(([10.0, 10.0, 0.0], 36)), [0.0; 3], 1);
        for _ in 0..300 {
            assert!(!finder.look(&[Some(&b)], [4.0, 10.0, 2.0]));
        }
        assert!(!finder.found());
        assert!(finder.report().contains("0 looks"));
    }
}

//! The track's name, shown for a moment when it changes (`LARP_RADIO_TITLE`, on by default): what
//! reads it (Spotify's media session, the folder player's tags) is elsewhere; this is the wording
//! and the memory of what was shown, so that a track is announced once.

use std::path::Path;

/// How long the title shows.
pub(crate) const SHOWN: std::time::Duration = std::time::Duration::from_secs(3);
/// How often the player is asked what it plays while the music is wanted.
pub(crate) const EVERY: std::time::Duration = std::time::Duration::from_millis(750);

/// "Artist — Title"; the title alone when there is no artist; the file's name without its
/// extension when there are no tags (a folder's file); `None` when there is nothing to say.
pub(crate) fn display(artist: Option<&str>, title: Option<&str>, file: Option<&Path>) -> Option<String> {
    let clean = |s: Option<&str>| s.map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
    match (clean(artist), clean(title)) {
        (Some(a), Some(t)) => Some(format!("{a} — {t}")),
        (None, Some(t)) => Some(t),
        // An artist and no title is not a track's name: the file's, when there is one.
        _ => file.and_then(|f| f.file_stem()).and_then(|n| clean(n.to_str())),
    }
}

/// What was announced last: a track is announced when its text is not the one before.
#[derive(Debug, Default)]
pub(crate) struct Announcer {
    last: Option<String>,
}

impl Announcer {
    /// `now` is what the player says it plays; the text to show if it is a new track.
    pub(crate) fn step(&mut self, now: Option<String>) -> Option<String> {
        let now = now.filter(|t| !t.is_empty())?;
        if self.last.as_deref() == Some(now.as_str()) {
            return None;
        }
        self.last = Some(now.clone());
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_artist_and_the_title_are_joined_by_a_dash() {
        assert_eq!(display(Some("Daft Punk"), Some("Digital Love"), None).as_deref(), Some("Daft Punk — Digital Love"));
        assert_eq!(display(Some("  Daft   Punk "), Some("Digital\tLove"), None).as_deref(), Some("Daft Punk — Digital Love"));
    }

    #[test]
    fn without_an_artist_the_title_stands_alone_and_without_tags_the_file_names_it() {
        assert_eq!(display(None, Some("Digital Love"), None).as_deref(), Some("Digital Love"));
        assert_eq!(display(Some(""), Some("Digital Love"), None).as_deref(), Some("Digital Love"));
        let file = Path::new("D:/musique/album/03 - Nightcall.flac");
        assert_eq!(display(None, None, Some(file)).as_deref(), Some("03 - Nightcall"));
        assert_eq!(display(Some("Kavinsky"), None, Some(file)).as_deref(), Some("03 - Nightcall"), "an artist alone is not a name");
        assert_eq!(display(None, Some("  "), Some(file)).as_deref(), Some("03 - Nightcall"));
        assert_eq!(display(None, None, None), None);
        assert_eq!(display(Some("A"), None, None), None);
    }

    #[test]
    fn a_track_is_announced_once_and_again_when_it_changes() {
        let mut a = Announcer::default();
        assert_eq!(a.step(None), None, "nothing is read yet");
        assert_eq!(a.step(Some("A — One".into())).as_deref(), Some("A — One"));
        assert_eq!(a.step(Some("A — One".into())), None, "the same track is not announced again");
        assert_eq!(a.step(None), None, "a moment with no title (the app between two tracks) keeps what was said");
        assert_eq!(a.step(Some("A — One".into())), None);
        assert_eq!(a.step(Some("B — Two".into())).as_deref(), Some("B — Two"));
        assert_eq!(a.step(Some(String::new())), None);
        assert_eq!(a.step(Some("A — One".into())).as_deref(), Some("A — One"), "going back is a change");
    }
}
